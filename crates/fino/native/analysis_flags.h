#pragma once

// Parse nodes and their inline visitors have the same definitions in both
// the analyzer and runtime. Include them before aliasing parser flags.
#include "Luau/Ast.h"
#include "Luau/Common.h"
#include "Luau/ExperimentalFlags.h"

// Analysis has its own parser with the upstream CLI's syntax flags. The
// lexer, AST nodes, compiler, and VM still come from mlua's Luau libraries.
#define Parser FinoAnalysisParser
#define TempVector FinoAnalysisTempVector
#define AttributeEntry FinoAnalysisAttributeEntry
#define deprecatedArgsValidator finoAnalysisDeprecatedArgsValidator
#define kAttributeEntries finoAnalysisAttributeEntries
#define kAttributeEntries_DEPRECATED finoAnalysisAttributeEntriesDeprecated
#define kDebugAttributeEntries finoAnalysisDebugAttributeEntries
#define luau_telemetry_parsed_return_type_variadic_with_type_suffix fino_analysis_return_type_telemetry

#define LuauRecursionLimit FinoAnalysisLuauRecursionLimit
#define LuauTypeLengthLimit FinoAnalysisLuauTypeLengthLimit
#define LuauParseErrorLimit FinoAnalysisLuauParseErrorLimit
#define LuauSolverV2 FinoAnalysisLuauSolverV2
#define DebugLuauReportReturnTypeVariadicWithTypeSuffix FinoAnalysisReturnTypeVariadicWithTypeSuffix
#define LuauExportValueSyntax FinoAnalysisLuauExportValueSyntax
#define DebugLuauNoInline FinoAnalysisDebugLuauNoInline
#define DebugLuauUserDefinedClasses FinoAnalysisDebugLuauUserDefinedClasses
#define LuauAllowGlobalDeclarationToBeCalledClass FinoAnalysisLuauAllowGlobalDeclarationToBeCalledClass
#define LuauSingleTypeOptionalPackReturnsAttributeParens FinoAnalysisLuauSingleTypeOptionalPackReturnsAttributeParens
#define LuauExperimentalIfLocalSyntax FinoAnalysisLuauExperimentalIfLocalSyntax
#define LuauExperimentalWhileLocalSyntax FinoAnalysisLuauExperimentalWhileLocalSyntax
#define LuauDeclarationFixCrashOnBadUnicode FinoAnalysisLuauDeclarationFixCrashOnBadUnicode

// Ast.h already declared the runtime copy before the aliases above.
LUAU_FASTFLAG(DebugLuauUserDefinedClasses)

// Give analyzer flags private registry names too, so a Rust host setting
// a runtime flag by name still reaches the runtime's copy.
#undef LUAU_FASTFLAGVARIABLE
#define LUAU_FASTFLAGVARIABLE(flag) \
    namespace FFlag \
    { \
    Luau::FValue<bool> flag("FinoAnalysis" #flag, strncmp(#flag, "Luau", 4) == 0 && !Luau::isAnalysisFlagExperimental(#flag), false); \
    }

#undef LUAU_FASTINTVARIABLE
#define LUAU_FASTINTVARIABLE(flag, value) \
    namespace FInt \
    { \
    Luau::FValue<int> flag("FinoAnalysis" #flag, value, false); \
    }

#undef LUAU_DYNAMIC_FASTFLAGVARIABLE
#define LUAU_DYNAMIC_FASTFLAGVARIABLE(flag, value) \
    namespace DFFlag \
    { \
    Luau::FValue<bool> flag("FinoAnalysis" #flag, value, true); \
    }

#undef LUAU_FLAGVERSION
#define LUAU_FLAGVERSION(flag, version) \
    static Luau::FValueVersionSetter fino_analysis_##flag##_version("FinoAnalysis" #flag, version);
