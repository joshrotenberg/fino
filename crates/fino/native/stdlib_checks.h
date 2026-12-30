#pragma once

#include "Luau/Ast.h"
#include "Luau/Frontend.h"
#include "Luau/StringUtils.h"
#include "Luau/Type.h"

#include <algorithm>
#include <map>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

// Checks that need to know which modules belong to Fino's standard library.
namespace fino
{

// Import paths of the standard modules in this check, by module name.
using StandardModules = std::map<Luau::ModuleName, std::string>;

struct Finding
{
    Luau::Location literal;
    Luau::Location key;
    std::string message;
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

// Reports unknown keys in option table literals. The expected types are only
// available until the analyzer finishes the module.
struct OptionLiterals : Luau::AstVisitor
{
    const Luau::Module& module;
    const StandardModules& standard;
    std::vector<Finding>& findings;

    OptionLiterals(const Luau::Module& module, const StandardModules& standard, std::vector<Finding>& findings)
        : module(module), standard(standard), findings(findings)
    {
    }

    bool visit(Luau::AstExprTable* literal) override
    {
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
        return finding.literal == error.location;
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
    auto module = origin == standard.end() ? nullptr : frontend.moduleResolver.getModule(origin->first);
    auto exported = module ? Luau::first(module->returnType) : std::nullopt;
    auto* exportedTable = exported ? Luau::get<Luau::TableType>(Luau::follow(*exported)) : nullptr;
    // The error holds a copy of the export, with the same origin.
    if (exportedTable && exportedTable->definitionModuleName == table->definitionModuleName &&
        exportedTable->definitionLocation == table->definitionLocation)
        return "Module '" + origin->second + "' has no '" + shown(key) + "'." + suggestion(key, propertyNames(*table));
    return std::nullopt;
}

} // namespace fino
