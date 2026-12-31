#pragma once

#include "Luau/Ast.h"
#include "Luau/Frontend.h"
#include "Luau/StringUtils.h"
#include "Luau/Type.h"
#include "Luau/TypePack.h"

#include <algorithm>
#include <map>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <vector>

// Checks that need to know which modules belong to Fino's standard library.
namespace fino
{

// Import paths of the standard modules in this check, by module name.
using StandardModules = std::map<Luau::ModuleName, std::string>;

struct Finding
{
    std::optional<Luau::Location> literal;
    Luau::Location key;
    std::string message;
    std::optional<Luau::ModuleName> callImport = std::nullopt;
};

// The longest part of a key that a message shows. No accepted name is as long.
constexpr size_t MAX_KEY = 64;

// A key can hold any bytes, such as a newline or a terminal escape.
inline std::string shown(std::string_view key)
{
    return Luau::escape(key.substr(0, MAX_KEY)) + (key.size() > MAX_KEY ? "..." : "");
}

inline bool extendsAtUnderscore(std::string_view text, std::string_view prefix)
{
    return text.size() > prefix.size() && text[prefix.size()] == '_' && text.substr(0, prefix.size()) == prefix;
}

inline std::optional<std::string> closest(std::string_view key, const std::vector<std::string>& names)
{
    if (key.size() > MAX_KEY)
        return std::nullopt;
    const size_t typos = std::max<size_t>(1, key.size() / 3);
    std::optional<std::string> best;
    size_t bestDistance = 0;
    for (const auto& name : names)
    {
        size_t distance = Luau::editDistance(key, name);
        // A dropped or added word, as in `timeout_ms` for `timeout`, counts as two typos.
        if (extendsAtUnderscore(name, key) || extendsAtUnderscore(key, name))
            distance = std::min<size_t>(distance, 2);
        else if (distance > typos || distance >= name.size())
            continue;
        if (!best || distance < bestDistance)
        {
            best = name;
            bestDistance = distance;
        }
    }
    return best;
}

inline std::string suggestion(std::string_view key, const std::vector<std::string>& names)
{
    auto name = closest(key, names);
    return name ? " Did you mean '" + *name + "'?" : "";
}

inline std::vector<std::string> propertyNames(const Luau::TableType& table)
{
    std::vector<std::string> names;
    for (const auto& [name, _] : table.props)
        names.push_back(name);
    return names;
}

inline bool endsWith(std::string_view text, std::string_view suffix)
{
    return text.size() >= suffix.size() && text.substr(text.size() - suffix.size()) == suffix;
}

// The option table type that a literal is expected to have, or null for any
// other expected type. Standard modules name these types `...Options` or
// `Settings` and declare each as a single table. A parameter can add unnamed
// tables that hold some of the same options, as `@fino/sqlite` does.
inline const Luau::TableType* optionTable(Luau::TypeId expected, const StandardModules& standard)
{
    expected = Luau::follow(expected);
    if (auto* alternatives = Luau::get<Luau::UnionType>(expected))
    {
        // A table literal can only satisfy a table arm of `Options?`.
        const Luau::TableType* options = nullptr;
        std::vector<const Luau::TableType*> partial;
        for (const Luau::TypeId& arm : alternatives->options)
        {
            Luau::TypeId type = Luau::follow(arm);
            if (Luau::get<Luau::PrimitiveType>(type) || Luau::get<Luau::SingletonType>(type))
                continue;
            if (auto* named = optionTable(type, standard))
            {
                if (options)
                    return nullptr;
                options = named;
            }
            else if (auto* table = Luau::get<Luau::TableType>(type); table && !table->name && !table->indexer)
                partial.push_back(table);
            else
                return nullptr;
        }
        for (const auto* table : partial)
            for (const auto& [name, _] : table->props)
                if (!options || !options->props.count(name))
                    return nullptr;
        return options;
    }

    auto* table = Luau::get<Luau::TableType>(expected);
    if (!table || table->indexer || !table->name || !standard.count(table->definitionModuleName))
        return nullptr;
    return endsWith(*table->name, "Options") || *table->name == "Settings" ? table : nullptr;
}

inline const Luau::AstExpr* receiver(const Luau::AstExpr* expr, bool literalOnly)
{
    if (auto* field = expr->as<Luau::AstExprIndexName>())
        return field->expr;
    if (auto* field = expr->as<Luau::AstExprIndexExpr>(); field && (!literalOnly || field->index->is<Luau::AstExprConstantString>()))
        return field->expr;
    return nullptr;
}

// A function's type can come from an annotation on a different value. Trace
// immutable local aliases back to an actual require before trusting its type.
struct CallBindings : Luau::AstVisitor
{
    std::unordered_map<const Luau::AstLocal*, const Luau::AstExpr*> initializers;
    std::unordered_set<const Luau::AstLocal*> assigned;
    std::vector<const Luau::AstExpr*> writtenReceivers;
    // Values stored or forwarded outside an immutable local binding.
    std::vector<const Luau::AstExpr*> escapedValues;
    bool requireAssigned = false;

    bool visit(Luau::AstStatLocal* statement) override
    {
        for (size_t i = 0; i < std::min(statement->vars.size, statement->values.size); ++i)
            initializers.emplace(statement->vars.data[i], statement->values.data[i]);
        return true;
    }

    void recordWrite(const Luau::AstExpr* target)
    {
        if (auto* local = target->as<Luau::AstExprLocal>())
            assigned.insert(local->local);
        else if (auto* global = target->as<Luau::AstExprGlobal>(); global && global->name == "require")
            requireAssigned = true;
        else if (auto* base = receiver(target, false))
        {
            writtenReceivers.push_back(base);
            if (auto* indexed = target->as<Luau::AstExprIndexExpr>())
                escapedValues.push_back(indexed->index);
        }
    }

    bool visit(Luau::AstStatAssign* statement) override
    {
        for (const auto* target : statement->vars)
            recordWrite(target);
        for (const auto* value : statement->values)
            escapedValues.push_back(value);
        return true;
    }

    bool visit(Luau::AstStatCompoundAssign* statement) override
    {
        recordWrite(statement->var);
        return true;
    }

    bool visit(Luau::AstStatFunction* statement) override
    {
        recordWrite(statement->name);
        return true;
    }

    bool visit(Luau::AstStatReturn* statement) override
    {
        for (const auto* value : statement->list)
            escapedValues.push_back(value);
        return true;
    }

    bool visit(Luau::AstExprTable* literal) override
    {
        for (const auto& item : literal->items)
        {
            if (item.key)
                escapedValues.push_back(item.key);
            escapedValues.push_back(item.value);
        }
        return true;
    }

    bool visit(Luau::AstExprIfElse* conditional) override
    {
        escapedValues.push_back(conditional->trueExpr);
        escapedValues.push_back(conditional->falseExpr);
        return true;
    }

    bool visit(Luau::AstExprBinary* binary) override
    {
        if (binary->op == Luau::AstExprBinary::And || binary->op == Luau::AstExprBinary::Or)
        {
            escapedValues.push_back(binary->left);
            escapedValues.push_back(binary->right);
        }
        return true;
    }

    const Luau::ModuleInfo* import(const Luau::AstExpr* expr, const Luau::RequireTraceResult& imports, bool stableOnly, bool allowIndex = true) const
    {
        if (stableOnly && requireAssigned)
            return nullptr;

        while (expr)
        {
            if (auto* group = expr->as<Luau::AstExprGroup>())
                expr = group->expr;
            else if (auto* local = expr->as<Luau::AstExprLocal>())
            {
                auto initializer = initializers.find(local->local);
                if (initializer == initializers.end() || (stableOnly && assigned.count(local->local)))
                    return nullptr;
                expr = initializer->second;
            }
            else if (auto* assertion = expr->as<Luau::AstExprTypeAssertion>(); assertion && !stableOnly)
                expr = assertion->expr;
            else if (expr->is<Luau::AstExprCall>())
                return imports.exprs.find(expr);
            else
                expr = allowIndex ? receiver(expr, stableOnly) : nullptr;
        }
        return nullptr;
    }
};

// Luau models ordinary functions as having a hidden variadic tail. Explicit
// variadics and unresolved packs have no demonstrable upper bound.
inline std::optional<size_t> maximumArity(Luau::TypePackId pack)
{
    auto [head, tail] = Luau::flatten(pack);
    if (tail)
    {
        auto* variadic = Luau::get<Luau::VariadicTypePack>(Luau::follow(*tail));
        if (!variadic || !variadic->hidden)
            return std::nullopt;
    }
    return head.size();
}

// Interface types can be copies but retain the export's definition location.
inline bool isModuleExport(const Luau::Frontend& frontend, const Luau::TableType& table)
{
    auto module = frontend.moduleResolver.getModule(table.definitionModuleName);
    auto exported = module ? Luau::first(module->returnType) : std::nullopt;
    auto* exportedTable = exported ? Luau::get<Luau::TableType>(Luau::follow(*exported)) : nullptr;
    return exportedTable && exportedTable->definitionModuleName == table.definitionModuleName
        && exportedTable->definitionLocation == table.definitionLocation;
}

using MutableModules = std::unordered_set<Luau::ModuleName>;

struct StandardChecks : Luau::AstVisitor
{
    const Luau::Frontend& frontend;
    const Luau::Module& module;
    const StandardModules& standard;
    const Luau::RequireTraceResult& imports;
    const CallBindings& bindings;
    MutableModules& mutableModules;
    std::vector<Finding>& findings;

    StandardChecks(const Luau::Frontend& frontend, const Luau::Module& module, const StandardModules& standard,
        const Luau::RequireTraceResult& imports, const CallBindings& bindings, MutableModules& mutableModules,
        std::vector<Finding>& findings)
        : frontend(frontend), module(module), standard(standard), imports(imports), bindings(bindings),
          mutableModules(mutableModules), findings(findings)
    {
        for (const auto* base : bindings.writtenReceivers)
            markMutable(base, true);
        for (const auto* value : bindings.escapedValues)
            markMutable(value, false);
    }

    void markMutable(const Luau::AstExpr* expr, bool isWrite)
    {
        if (const auto* imported = bindings.import(expr, imports, false, isWrite); imported && standard.count(imported->name))
            mutableModules.insert(imported->name);
        if (const auto* type = module.astTypes.find(expr))
            if (const auto* table = Luau::get<Luau::TableType>(Luau::follow(*type)); table
                && standard.count(table->definitionModuleName) && isModuleExport(frontend, *table))
                mutableModules.insert(table->definitionModuleName);
    }

    // The type functions of `@fino/cli` report the mistakes they find in a call
    // as strings that each start with '\1'. They are in the property `presence` of
    // a described value, or in the property "\1" of the values of a command line,
    // which `try_parse` returns in the property `args` of one branch.
    void reportProblems(const Luau::AstExprCall* call, Luau::TypeId type, bool inner = false)
    {
        type = Luau::follow(type);
        if (auto* alternatives = Luau::get<Luau::UnionType>(type))
        {
            for (const Luau::TypeId& arm : alternatives->options)
                if (Luau::get<Luau::TableType>(Luau::follow(arm)))
                    reportProblems(call, arm, inner);
            return;
        }
        auto* table = Luau::get<Luau::TableType>(type);
        if (!table)
            return;
        for (const char* name : {"presence", "\1"})
        {
            const auto found = table->props.find(name);
            if (found == table->props.end() || !found->second.readTy)
                continue;
            auto* text = Luau::get<Luau::StringSingleton>(Luau::get<Luau::SingletonType>(Luau::follow(*found->second.readTy)));
            if (!text || text->value.empty() || text->value.front() != '\1')
                continue;
            for (std::string_view rest = text->value; !rest.empty();)
            {
                rest.remove_prefix(1);
                const auto problem = rest.substr(0, rest.find('\1'));
                rest.remove_prefix(problem.size());
                findings.push_back({std::nullopt, call->location, printable(problem)});
            }
        }
        // A type can contain itself, so go no further than this.
        if (inner)
            return;
        const auto kind = table->props.find("kind");
        const auto args = table->props.find("args");
        if (kind != table->props.end() && args != table->props.end() && args->second.readTy)
            reportProblems(call, *args->second.readTy, true);
    }

    // A name in a message can hold control characters, which a terminal acts on.
    static std::string printable(std::string_view text)
    {
        std::string result;
        for (const char c : text)
            if (static_cast<unsigned char>(c) < 0x20 || c == 0x7f)
                result += "\\" + std::to_string(static_cast<unsigned char>(c));
            else
                result += c;
        return result;
    }

    bool visit(Luau::AstExprCall* call) override
    {
        // A function can mutate a module table passed to it, as rawset does.
        for (const auto* arg : call->args)
            markMutable(arg, false);
        if (module.mode == Luau::Mode::NoCheck)
            return true;

        // The original call type can also be a callable table's metamethod.
        // That call convention adds another implicit argument.
        const auto* callee = module.astTypes.find(call->func);
        if (!callee || !Luau::get<Luau::FunctionType>(Luau::follow(*callee)))
            return true;
        const auto& called = Luau::get<Luau::FunctionType>(Luau::follow(*callee))->definition;
        const auto definer = called && called->definitionModuleName ? standard.find(*called->definitionModuleName) : standard.end();
        if (definer != standard.end() && definer->second == "@fino/cli")
        {
            // The last call in a list of values has a pack of results.
            const auto* pack = module.astTypePacks.find(call);
            const auto* single = module.astTypes.find(call);
            if (const auto result = pack ? Luau::first(*pack) : single ? std::optional(*single) : std::nullopt)
                reportProblems(call, *result);
        }
        const auto* type = module.astOriginalCallTypes.find(call->func);
        const auto* function = type ? Luau::get<Luau::FunctionType>(Luau::follow(*type)) : nullptr;
        if (!function || !function->definition || !function->definition->definitionModuleName)
            return true;
        const auto& definition = *function->definition->definitionModuleName;
        const auto owningModule = standard.find(definition);
        if (owningModule == standard.end() || owningModule->second.rfind("@fino/", 0) != 0)
            return true;

        const auto* imported = bindings.import(call->func, imports, true);
        const auto origin = imported ? standard.find(imported->name) : standard.end();
        if (origin == standard.end() || origin->second.rfind("@fino/", 0) != 0)
            return true;

        const auto maximum = maximumArity(function->argTypes);
        if (!maximum)
            return true;
        const size_t implicit = call->self ? 1 : 0;
        size_t actual = call->args.size + implicit;
        bool open = false;
        if (call->args.size)
        {
            const auto* last = call->args.data[call->args.size - 1];
            if (last->is<Luau::AstExprCall>() || last->is<Luau::AstExprVarargs>())
            {
                --actual;
                if (const auto* pack = module.astTypePacks.find(last))
                {
                    auto [head, tail] = Luau::flatten(*pack);
                    actual += head.size();
                    open = tail.has_value();
                }
                else
                    open = true;
            }
        }
        if (actual <= *maximum)
            return true;

        auto location = call->location;
        if (call->args.size && *maximum >= implicit)
            location = call->args.data[std::min(*maximum - implicit, call->args.size - 1)]->location;
        findings.push_back({std::nullopt, location, "Function from '" + origin->second + "' takes at most "
            + std::to_string(*maximum) + (*maximum == 1 ? " argument, got " : " arguments, got ")
            + (open ? "at least " : "") + std::to_string(actual) + (call->self ? " (including the receiver)." : "."), origin->first});
        return true;
    }

    // Report unknown keys using the literal's expected type, available until
    // the analyzer finishes the module.
    bool visit(Luau::AstExprTable* literal) override
    {
        if (module.mode == Luau::Mode::NoCheck)
            return true;
        const Luau::TypeId* expected = module.astExpectedTypes.find(literal);
        const Luau::TableType* options = expected ? optionTable(*expected, standard) : nullptr;
        if (!options)
            return true;

        for (const auto& item : literal->items)
        {
            auto* key = item.key ? item.key->as<Luau::AstExprConstantString>() : nullptr;
            if (!key)
                continue;
            std::string name(key->value.data, key->value.size);
            if (options->props.count(name))
                continue;
            auto accepted = propertyNames(*options);
            std::string message = "Unknown option '" + shown(name) + "'." + suggestion(name, accepted) + " Accepted options: ";
            for (size_t i = 0; i < accepted.size(); ++i)
                message += (i ? ", " : "") + accepted[i];
            findings.push_back({literal->location, key->location, std::move(message)});
        }
        return true;
    }
};

// The analyzer can also report the whole literal as a mismatch, without naming
// the key. The finding says what to change, so it stands alone.
inline bool coveredByFinding(const Luau::TypeError& error, const std::vector<Finding>& findings)
{
    return Luau::get_if<Luau::TypeMismatch>(&error.data) && std::any_of(findings.begin(), findings.end(), [&](const Finding& finding) {
        return finding.literal && *finding.literal == error.location;
    });
}

// The analyzer prints a standard module's whole type when a key is missing
// from it. Name the module instead.
inline std::optional<std::string> missingExport(const Luau::Frontend& frontend, const Luau::TypeError& error, const StandardModules& standard)
{
    Luau::TypeId type;
    std::string key;
    if (auto* unknown = Luau::get_if<Luau::UnknownProperty>(&error.data))
        type = unknown->table, key = unknown->key;
    else if (auto* similar = Luau::get_if<Luau::UnknownPropButFoundLikeProp>(&error.data))
        type = similar->table, key = similar->key;
    else
        return std::nullopt;

    type = Luau::follow(type);
    auto* table = Luau::get<Luau::TableType>(type);
    if (!table)
        return std::nullopt;
    auto origin = standard.find(table->definitionModuleName);
    if (origin != standard.end() && isModuleExport(frontend, *table))
        return "Module '" + origin->second + "' has no '" + shown(key) + "'." + suggestion(key, propertyNames(*table));
    return std::nullopt;
}

} // namespace fino
