#include "Luau/BuiltinDefinitions.h"
#include "Luau/ConfigResolver.h"
#include "Luau/Frontend.h"

#include "stdlib_checks.h"

#include <charconv>
#include <exception>
#include <string_view>
#include <unordered_map>

extern "C" {

struct FinoSource {
    const char* data;
    size_t size;
    // The import path of a standard module. Empty for the caller's own files.
    const char* standardName;
    size_t standardNameSize;
};

using FinoReport = void (*)(void* context, const char* name, size_t nameSize, unsigned line, unsigned column,
    unsigned endLine, unsigned endColumn, bool warning, const char* kind, size_t kindSize,
    const char* message, size_t messageSize);

}

namespace {

std::string fileName(size_t index)
{
    return std::to_string(index) + ".luau";
}

std::optional<size_t> fileIndex(std::string_view name)
{
    constexpr std::string_view suffix = ".luau";
    if (name.size() <= suffix.size() || name.substr(name.size() - suffix.size()) != suffix)
        return std::nullopt;

    if (name.front() == '0' && name.size() != suffix.size() + 1)
        return std::nullopt;

    size_t index;
    const char* end = name.data() + (name.size() - suffix.size());
    auto parsed = std::from_chars(name.data(), end, index);
    if (parsed.ec != std::errc() || parsed.ptr != end)
        return std::nullopt;
    return index;
}

struct StagedFiles : Luau::FileResolver {
    const FinoSource* sources;
    size_t count;

    StagedFiles(const FinoSource* sources, size_t count)
        : sources(sources), count(count)
    {
    }

    std::optional<Luau::SourceCode> readSource(const Luau::ModuleName& name) override
    {
        if (auto index = fileIndex(name); index && *index < count)
        {
            const FinoSource& source = sources[*index];
            return Luau::SourceCode{{source.data, source.size}, Luau::SourceCode::Module};
        }
        return std::nullopt;
    }

    std::optional<Luau::ModuleInfo> resolveModule(
        const Luau::ModuleInfo*, Luau::AstExpr* expr, const Luau::TypeCheckLimits&
    ) override
    {
        // Fino has already resolved each import and rewritten it as "./N".
        // Only the supplied graph is visible through this resolver.
        auto* literal = expr->as<Luau::AstExprConstantString>();
        if (!literal)
            return std::nullopt;

        std::string_view path{literal->value.data, literal->value.size};
        if (path.substr(0, 2) != "./")
            return std::nullopt;
        path.remove_prefix(2);
        std::string name = std::string(path) + ".luau";
        if (auto index = fileIndex(name); index && *index < count)
            return Luau::ModuleInfo{fileName(*index)};
        return std::nullopt;
    }
};

struct Reporter {
    FinoReport callback;
    void* context;

    void raw(std::string_view message) const
    {
        constexpr std::string_view kind = "AnalyzerError";
        callback(context, "", 0, 0, 0, 0, 0, false, kind.data(), kind.size(), message.data(), message.size());
    }

    void diagnostic(std::string_view name, const Luau::Location& loc, std::string_view kind, const std::string& text,
        bool warning = false) const
    {
        callback(context, name.data(), name.size(), loc.begin.line, loc.begin.column, loc.end.line, loc.end.column, warning,
            kind.data(), kind.size(), text.data(), text.size());
    }
};

bool analyze(const FinoSource* sources, size_t count, const size_t* roots, size_t rootCount, Reporter report)
{
    StagedFiles files{sources, count};
    Luau::NullConfigResolver config;
    config.defaultConfig.mode = Luau::Mode::Nonstrict;

    Luau::FrontendOptions options;
    options.runLintChecks = true;
    fino::StandardModules standard;
    for (size_t i = 0; i < count; ++i)
        if (sources[i].standardNameSize)
            standard.emplace(fileName(i), std::string(sources[i].standardName, sources[i].standardNameSize));
    std::unordered_map<Luau::ModuleName, std::vector<fino::Finding>> findings;
    // A standard export table loaded by one module is shared by its importers.
    fino::MutableModules mutableModules;
    Luau::Frontend frontend(Luau::SolverMode::New, &files, &config, options);
    frontend.options.customModuleCheck = [&](const Luau::SourceModule& source, const Luau::Module& module)
    {
        if (module.mode == Luau::Mode::NoCheck || !source.root)
            return;
        const auto imports = frontend.requireTrace.find(source.name);
        if (imports == frontend.requireTrace.end())
            return;
        fino::CallBindings bindings;
        source.root->visit(&bindings);
        fino::StandardChecks checks{frontend, module, standard, imports->second, bindings, mutableModules, findings[source.name]};
        source.root->visit(&checks);
    };
    Luau::registerBuiltinGlobals(frontend, frontend.globals);
    Luau::freeze(frontend.globals.globalTypes);

    for (size_t i = 0; i < rootCount; ++i)
        frontend.queueModuleCheck(fileName(roots[i]));

    bool passed = true;
    for (const auto& name : frontend.checkQueuedModules())
    {
        auto result = frontend.getCheckResult(name, false);
        if (!result || !frontend.getSourceModule(name))
        {
            report.raw("could not read analyzer result for " + name);
            passed = false;
            continue;
        }

        const auto& moduleFindings = findings[name];
        for (const auto& error : result->errors)
        {
            if (error.moduleName == name && fino::coveredByFinding(error, moduleFindings))
                continue;
            if (auto* syntax = Luau::get_if<Luau::SyntaxError>(&error.data))
                report.diagnostic(error.moduleName, error.location, "SyntaxError", syntax->message);
            else if (auto message = fino::missingExport(frontend, error, standard))
                report.diagnostic(error.moduleName, error.location, "TypeError", *message);
            else
                report.diagnostic(error.moduleName, error.location, "TypeError", Luau::toString(error, {&files}));
        }
        for (const auto& finding : moduleFindings)
        {
            if (finding.callImport && mutableModules.count(*finding.callImport))
                continue;
            report.diagnostic(name, finding.key, "TypeError", finding.message);
            passed = false;
        }

        for (const auto& lint : result->lintResult.errors)
            report.diagnostic(name, lint.location, Luau::LintWarning::getName(lint.code), lint.text);
        for (const auto& lint : result->lintResult.warnings)
            report.diagnostic(name, lint.location, Luau::LintWarning::getName(lint.code), lint.text, true);

        passed &= result->errors.empty() && result->lintResult.errors.empty();
    }

    return passed;
}

} // namespace

extern "C" int fino_luau_analyze(
    const FinoSource* sources, size_t count, const size_t* roots, size_t rootCount, FinoReport report, void* context
) noexcept
{
    Reporter reporter{report, context};
    try
    {
        return analyze(sources, count, roots, rootCount, reporter) ? 0 : 1;
    }
    catch (const Luau::InternalCompilerError& error)
    {
        reporter.diagnostic(error.moduleName.value_or("<unknown module>"), error.location.value_or(Luau::Location{}),
            "InternalCompilerError", error.message);
    }
    catch (const std::exception& error)
    {
        reporter.raw(error.what());
    }
    catch (...)
    {
        reporter.raw("internal Luau analyzer failure");
    }

    return 1;
}
