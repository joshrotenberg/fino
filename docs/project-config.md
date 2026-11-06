# Exploring fino.fnl as the project entry point

On November 5 the user selected an evaluation of `fino.fnl` (correcting the
initial `fino.lua` suggestion) as a Babashka-like project file. This is a bounded
design/explicit-run experiment, not an implemented project-loader replacement.
The current data-only fino.toml, paths and task behavior remain unchanged.
On November 6 the user selected actual fino.fnl project loading next. The
[FL1 loading contract](fennel-project-loading.md) supersedes the open choices
below: executable setup may run for queries, task bodies remain deferred, and
existing TOML APIs retain their data-only behavior. The explicit embedding loader
landed in FL1-B; FL1-C adds CLI loading/query/dispatch and separate examples.
Acceptance evidence is in [progress](progress.md). The remaining assessment
records the earlier choices, superseded by that loading contract.

[Babashka's project/task documentation](https://book.babashka.org/#project-setup)
shows why a project entry point matters: paths, dependency declarations, named
tasks and task discovery live together. Fino should carry that workflow into
ordinary Fennel/Lua modules without copying a separate task-expression language
or assuming dependency resolution already exists.

## What works with the existing interpreter

A temporary file explicitly run as a normal Fennel script returned a project-like
table with version/paths, task metadata, a callable function and captured state.
The REPL inspected the table, called the function and displayed its docstring.
No new syntax, host API or task engine was needed for those values.

The small experiment had this shape (illustrative, not a supported manifest):

```fennel
(local state {:task-calls 0})
{:version 1
 :paths ["."]
 :tasks {:hello {:description "Greet a name."
                 :run (fn [name]
                        "Return a greeting value."
                        (set state.task-calls (+ state.task-calls 1))
                        {:name name})}}}
```

In the actual probe, a top-level print emitted CONFIG_EVALUATED during loading;
the task-call count stayed zero until the function was explicitly invoked, then
became one. Function help did not invoke the body again. This proves the ordinary
value/closure/metadata model, while making the configuration-effects tradeoff
visible. It does not prove new automatic discovery, paths, caching or dispatch.

## Options and the decision to evaluate next

| Project form | Useful property | Required decision |
| --- | --- | --- |
| Current fino.toml with module/export strings | Static Rust-side help/discovery before VM creation; no config execution | More verbose references, with reusable function bodies in ordinary modules |
| Executable fino.fnl returning metadata and function references | Familiar primary language, ordinary functions/closures and computed setup | Loading config executes code/macros; task bodies can stay lazy but config effects are possible |
| Literal-only Fennel data reader | Could retain inert discovery for a restricted data form | Introduces restricted-reader semantics and cannot simply evaluate arbitrary Fennel while promising no effects |

The next bounded configuration spike should evaluate the executable module form
against real dev/example tasks, keeping function bodies in reusable modules as
they grow. Dependencies should be required on demand where practical so optional
tools do not break unrelated tasks. Direct function values and lazy module/export
references deserve comparison; this document does not settle their final schema.

Before changing the loader, specify:

- Discovery/precedence and explicit selection when fino.fnl and fino.toml coexist,
  script-adjacent lookup, failure behavior and relative path bases.
- When the compiler/config runs for listing, help, script execution and REPL;
  whether effect-free metadata needs a separate static source. Executing arbitrary
  Fennel cannot preserve the current no-config-effects guarantee automatically.
- Bootstrap imports before returned paths are installed, optional dependencies,
  compile-time macro imports, caching/reload and session scope/returned identities.
- Embedding API boundaries: Project::load currently returns static descriptions
  without a VM. Live function-valued configuration needs an explicit runtime
  evaluation step rather than silently changing that API's behavior.
- Check/compile behavior: existing runtime bodies remain unexecuted and macro
  effects stay explicit; evaluating a new config must not be an accidental side
  effect of checking an unrelated script.

This reopens evaluation of the project-file design, not native loading, agents,
editors, a task graph engine or a package resolver. Implementing new discovery
or changing the effect contract needs a concrete reviewed design after the spike.

## Data formats remain toolbox capabilities

`fino.fnl` is a project/workflow interface candidate. General JSON and TOML
reading/writing remain useful for task inputs, application configuration, tool
outputs and other systems. The user explicitly reaffirmed both. JSON is the
completed C2 implementation; TOML data APIs belong on the reusable-library roadmap
with existing Lua packages qualified before a replacement is written. The
existing Rust TOML manifest reader is not a general script-level TOML library.

JSON support does not select JSON as a project manifest, and evaluating Fennel
configuration does not remove data-format work. No general TOML library is
implemented by this investigation.
