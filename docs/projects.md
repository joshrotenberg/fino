# Projects and ordinary-function tasks

Fino supports executable `fino.fnl` and data-only `fino.toml`. Both select named
ordinary functions with explicit module paths; neither introduces a task language.
Fennel queries evaluate config setup but do not dispatch task bodies. TOML queries
return before creating a VM, importing modules, running startup or calling tasks.
See the [Fennel loading contract](fennel-project-loading.md) for its function-valued
schema and effects; the static TOML form remains:

```toml
version = 1
paths = ["src", "vendor"]
macro-paths = ["macros", "src"]

[tasks.report]
module = "tools.report"
function = "run"
description = "Report explicit files."
args = ["FILE..."]
```

The task module is ordinary code. For example, `src/tools/report.fnl` could return:

```fennel
{:run (fn [...]
        "Accept positional strings; return a useful live value."
        (local filenames [...])
        (print (table.concat filenames ", "))
        {:files filenames})}
```

It can be required and called directly at the REPL, from another function or a
script. Task functions have no special syntax or implicit lifecycle. The module
must return a table; `function` names a raw key containing an actual function.
There is no getter invocation or dotted nested-export interpretation. Lua modules
work too. Module initializers may have effects when invoked or explicitly required;
they are not a static inspection mechanism.

## Commands and discovery

```sh
fino --tasks
fino --task-help report
fino --task report README.md "two words.txt"
fino --no-init --no-history -i --task report README.md
fino --project /path/to/project --tasks
fino --project /path/to/custom.toml --task report README.md
```

`--tasks` prints the selected manifest and task names in lexical order, with
descriptions and argument labels. `--task-help NAME` prints those fields plus the
module/export or function descriptor and manifest location. TOML queries validate
metadata only, so they cannot promise that a module exists or its export is
callable. Fennel queries evaluate config and validate actual function values,
without invoking task bodies; optional imports belong inside those bodies. Descriptions and
argument labels are static display metadata, not a parser, coercion or arity check.
Listing and static help stop quietly with status 0 if their stdout reader closes
early. Other output errors exit 1; neither path imports modules or runs task code.

Task commands discover the nearest directory containing `fino.fnl` or `fino.toml`
by walking from cwd up to filesystem root. If both names exist there, select a
file explicitly; ambiguity fails before evaluating either. An invalid/inaccessible nearest manifest is an error; Fino does not silently
try a parent project. A discovered directory named as either project file is also an error.
`--project PATH` selects exactly a file or a directory containing one project file, with
no parent search on failure. Relative explicit selections are cwd-relative. A
manifest symlink resolves to its target; module paths use the target's parent.

There are no bare task names or reserved task subcommands. A script named `tasks`,
`report` or `run` still runs as a script; use `--task NAME` to select a task.
Ordinary scripts, inline/stdin modes and REPL launches **do not automatically
discover projects**. Supply `--project` to enable project paths for those modes.
A malformed nearby project therefore doesn't break unrelated scripts/checking.

All Fino options precede `--task NAME`. Everything after the task name, including
`--help`, `-i`, `--project` and `--`, is passed to the function as positional string
arguments. `arg[0]` is `<task:NAME>`; `arg[1..n]` are those strings and `arg.n` is
their count. Positional parameters are a separate invocation snapshot; a module
initializer mutating global `arg` does not rewrite them. No shell parsing/interpolation is added. Task functions validate
their own arguments. Output uses the normal script route; returns are unprinted
unless inspected through `-i`, preserving original table/function/userdata values
and exact nil/false/multiple-return arity. Task failures exit 1; cooperative Unix
interruption exits 130. Caught failures and native blocking calls retain existing
runtime limits, and earlier effects are not rolled back.

`--tasks`/`--task-help` reject sources, task execution, `-i`, compilation, checking,
output destinations and language selection. `--task` rejects `--check`,
`--compile`, `--output` and `--language`: a task call is not a source file. Normal
script and module checking remains available separately. No task startup hooks,
dependency graph, retries, parallel scheduler or registry resolution exist.
Serial composition is ordinary function calls; a metadata-driven dependency
model requires a later justified increment.

## Module and macro paths

`paths` is an ordered list of literal **relative directory names**, anchored to
the resolved manifest parent. It defaults to `["."]`; an explicit `[]` adds no
project runtime roots. `macro-paths` defaults to `paths`; supply a separate list
to keep macro roots distinct. Missing directories are allowed, since listing/help
must remain usable before optional dependencies are prepared.

Directories aren't glob or package-path patterns. Semicolons, question marks and
Unicode names are treated literally, and `..` may refer to another prepared local
tree. Absolute/empty entries are rejected. This host boundary requires UTF-8
project roots; it does not claim arbitrary native-byte path support.

Search order remains:

1. Lua's existing loaded-module cache and preload entries.
2. The current file script's resolved root, when there is one.
3. Configured project directories, in manifest order (macro roots for macros).
4. Existing host Lua/Fennel paths and searchers.

Inside each runtime root, Lua source precedes Fennel source, with the existing
file/package-init candidates; macro lookup retains the existing macro suffix and
package rules. Projects do not enable native C loading. Every task import uses
project roots without inventing a script-file root. Persistent project roots also
serve later REPL/closure imports, while temporary script roots unwind normally.
Module caches and aliases remain ordinary Lua state; reconfiguration does not
clear them, and an existing cached name may still refer to the earlier module.

Neither cwd, `package.path`, Fennel path strings nor native-module paths are
rewritten. Relative data-file access and `.repl.fnl` stay cwd-based. Task execution
skips interactive startup until a requested `-i` handoff; `--no-init` and other
REPL options then apply normally.

For TOML, `--project PATH --check ...` and `--project PATH --compile ...` add explicit macro
search roots but do not initialize task modules, call tasks or load REPL startup.
Normal Fennel compile-time code still executes. Checking is per requested source,
not recursive verification of a project's tasks or dependencies. Selecting a
Fennel project with these operations fails before config evaluation; instead
check/compile fino.fnl as an ordinary source, or use TOML project macro roots.
TOML rejects
unknown fields and duplicate keys; version must be 1. Task names are ASCII
identifiers with letters/underscore followed by letters/digits/underscore/hyphen;
module names use such segments separated by dots. Export names are nonempty
literal strings. Control characters in display metadata are rejected.
Task names and export keys are case-sensitive; module files follow the native
filesystem's case behavior.

## Try the included project

After `cargo build --offline --locked`, from the Fino checkout:

```sh
./target/debug/fino --project examples/project --tasks
./target/debug/fino --project examples/project --task-help report
./target/debug/fino --project examples/project --task hello Ada
./target/debug/fino --no-init --no-history --project examples/project -i --task report Cargo.toml .gitignore
```

The [manifest](../examples/project/fino.toml) points to the ordinary
[task module](../examples/project/src/tasks.fnl). Its report task reuses the
existing reporting library via an explicitly declared parent examples directory.
Data filenames above are relative to the caller, so run from another directory
by supplying appropriate data paths. At the resulting REPL:

```fennel
(local tasks (require :tasks))
(h tasks.report)
(s tasks.report)
(i workspace.files)
(tasks.hello :Ada)
```

## Serial composition is ordinary code

The example also exposes `compare LEFT RIGHT`. It compares byte/line/word counts,
not file contents:

```sh
./target/debug/fino --project examples/project --task-help compare
./target/debug/fino --no-init --no-history --project examples/project -i --task compare Cargo.toml .gitignore
```

The task is a direct sequence of calls:

```fennel
(local left (report left-file))
(local right (report right-file))
(local comparison (compare-reports left right))
(print (comparison.describe))
comparison
```

Each `report` prints its row and returns an ordinary workspace. The pure
`compare-reports` function retains `left` and `right` by identity and computes
right-minus-left deltas. It neither reads files nor prints. It can be called
directly with existing reports from a script, another task or the REPL:

```fennel
(local tasks (require :tasks))
(h tasks.compare-reports)
(i workspace.left.files)
(set workspace.left.bytes 0)
workspace.delta.bytes ; still the previously computed snapshot
(local fresh (tasks.compare-reports workspace.left workspace.right))
(= fresh.left workspace.left) ; true
```

Input tables stay live; deltas do not automatically recompute after input edits.
The comparison's `describe` closure reads its current delta table. The task checks
that exactly two filenames were supplied before either report runs.

An error stops normal evaluation. A missing first input prints no report; a
missing second input leaves the first report on stdout and prevents comparison
output. There is no automatic retry, rollback, result registry or task deduplication.
Comparing the same filename twice deliberately calls the reporting function twice.
Callers choose their own protected-call/error policy when needed. Help/listing
still read only metadata, even when the reporting module is broken or absent.

This is the initial serial dependency model: explicit functions, local values
and normal control flow. No manifest dependency graph is needed for this case.
The compiled functions also run in ordinary Lua with explicit module paths, without
a task scheduler or Fino-specific runtime calls. `tests/composition_pty.py` checks
order and signed deltas, failure output, pure reuse, live identity/snapshots,
help/source and source-free compiled execution after removing the original tree.

The [compiler task walkthrough](build-task.md) adds a real process consumer:
`compile FINO SOURCE OUTPUT [SOURCE OUTPUT]...`. Its ordinary `build.compile`
function retains process results and stops on failure; `build.run` selects the
task's shell-exit/summary policy. This consumer requires the host process module.

An embedding host can use `Project::load`/`discover`, inspect `tasks()` without
constructing a VM, then call `project.configure(&runtime)` before admitting a
session or running code. `project.invoke(&runtime, name, args)` calls one selected
function and returns live mlua values. Hosts own output sinks and signal handling,
as for other runtime operations; apply the project's paths explicitly first.

`tests/project.rs` and `tests/project_pty.py` exercise nearest/explicit discovery,
strict metadata, absent optional dependencies, literal and ordered roots, separate
macro paths, cache/script precedence, persistent late imports, cwd/arguments,
source and return identity/arity, no task effects in listing/help/check/compile,
public-function help/source, and real Ctrl-C task interruption.

## Executable Fennel projects

The separate [example](../examples/project-fennel/fino.fnl) returns ordinary
function descriptors and defers module/tool loading to task bodies:

```sh
./target/debug/fino --project examples/project-fennel --tasks
./target/debug/fino --project examples/project-fennel --task-help check
./target/debug/fino --no-init --no-history --project examples/project-fennel -i --task hello Ada
./target/debug/fino --project examples/project-fennel --task check cargo /absolute/path/to/fino
```

The hello task returns a live workspace without automatic output. At its prompt,
try `(workspace.greet)`, `(h workspace.hello)`, `(set workspace.name :Fino)` and
`(workspace.greet)` again. The [greeter module](../examples/project-fennel/src/greeter.fnl)
also exports its function for direct calls. The check task lazily reuses existing
`dev/fino_dev.fnl` and its explicit CARGO/ROOT/status contract. Queries still work
without that module/tool; importing it at config top level would change that.

Config code/macros execute once per command, before metadata/task dispatch. Setup
may print or fail; it is not sandboxed. The loader drains its Output connection
before query/task/REPL output, including failure; native Lua io keeps its normal
buffering/error contract, so explicitly check write/flush for ordered native I/O.
`--no-init` skips interactive startup, not selected config. Config errors and
interruption retain prior effects and prevent a successful `-i` handoff.

`tests/fennel_project_pty.py` exercises actual config/task calls, CLI/help boundaries,
other-cwd literal arguments, scripts/REPL, source check/compile exclusion, live
closure/return identities through -i/public embedding, real output failures and
Ctrl-C, and lazy dev tasks with recorded child argv/cwd/status and fail-fast cleanup.
