# A local compiler task with live process results

The included project's `compile` task is an ordinary Fennel consumer of
[`fino.process`](process.md). It compiles explicit source/output pairs in order,
stops at the first failure and retains each attempted command's captured result.
It follows the existing three-compiler loop in `examples/schema/prepare.py`;
that script and its package hashing/copying/receipt behavior are unchanged.

The reusable module is [build.fnl](../examples/project/src/build.fnl); the static
[task manifest](../examples/project/fino.toml) selects its `run` export. Listing
and help do not import it, inspect sources, check the executable or run compilers.
Requiring the module also performs no process/file I/O. Process support is
required only when its compile function is called explicitly.

## Build the reporting tool

After building Fino, run from this checkout:

```sh
./target/debug/fino --project examples/project --task prepare target/report-build/report
./target/debug/fino --project examples/project --task-help compile
./target/debug/fino --project examples/project --task compile ./target/debug/fino examples/report/summary.fnl target/report-build/report/summary.lua examples/summarize.fnl target/report-build/summarize.lua
./target/debug/fino target/report-build/summarize.lua Cargo.toml
```

The compiler task prints `Compiled 2 of 2 file(s).`. The final command runs the
generated reporting tool, which prints its normal file report. Each source is
compiled once; no redundant `--check` executes compile-time code a second time.
The compiler itself validates emitted Lua before committing a named artifact.
Macro output is captured in each process result's stderr, leaving task stdout
as the summary. Successful warnings/messages remain available for inspection.

All Fino flags precede `--task compile`; subsequent tokens are task arguments:

```text
compile FINO SOURCE OUTPUT [SOURCE OUTPUT]...
```

Supply the compiler explicitly. An absolute path is useful from another cwd;
a bare name uses PATH and a relative executable path is caller-cwd-relative.
Source/output pairs are also relative to caller cwd, which remains unchanged.
Project selection only supplies module paths; it does not implicitly set a build
root. Shell execution, glob expansion, directory creation and dependency discovery
are not performed by the compiler task. The preceding explicit
[preparation task](filesystem.md) creates the listed parent directories through
ordinary `fino.fs.mkdir` calls; it is also reusable from the REPL and embedding.
Quote paths with spaces in the calling shell. A source starting
with `-` is protected by the child's `--` option boundary.

## Explore a successful build

Add `--no-init --no-history -i` before `--task` to enter the REPL after success.
For example, repeat the preceding task command with those flags. Then:

```fennel
workspace.success          ; true
workspace.completed        ; 2
script-results.n           ; 1 (one ordinary build workspace)
(= workspace (. script-results 1)) ; true
(local step (. workspace.steps 1))
(i step.result)
step.result.stderr
(workspace.describe)
(local build (require :build))
(h build.compile)
(s build.compile)
```

Module/function names, workspace fields and described functions use existing
completion/help/inspection. Steps retain the actual process result/failure tables;
no serialization or replacement handle hides their bytes/status. Each step has
`source`, `output`, `argv` and either `result` or `failure`. Captured output remains
ordinary Lua byte strings. `describe` reads the current workspace without running
commands. Editing these tables changes data; it does not rerun compilers.

## Failure is explicit ordinary control flow

`build.compile(executable, source, output, ...)` returns a workspace on normal
compiler exit or operational process failure. It prints nothing. The workspace
has `success`, `total`, `completed`, `steps`, `describe` and, on failure, `failed`.
`failed` refers to the same last attempted step as the corresponding `steps`
entry. Never-attempted pairs are absent from `steps`, but included in `total`.

To inspect a failed compile rather than asserting task success:

```sh
./target/debug/fino --no-init --no-history --project examples/project -i -e '(local b (require :build)) (b.compile "./target/debug/fino" "missing.fnl" "target/missing.lua")'
```

At the prompt, inspect `workspace.failed.result.stderr` and `.code` for a compiler
exit, or `workspace.failed.failure.kind`, `.message` and optional `.partial` for
an operational failure such as a missing executable or output limit. The helper
itself does not turn a failed child exit into a failed parent process: callers
choose their policy. The task's `run` wrapper asserts `workspace.success`, prints
a summary only on success, and returns the same workspace. A failed task exits 1
with its formatted failure and captured diagnostic; it does not enter `-i`.
Child diagnostic coordinates describe the child source; a wrapper stack frame
describes where the parent presented that failure, not a new source attribution.

Interruption propagates the existing typed runtime error, rather than becoming
a false workspace success or an operational failure table. Unix CLI status stays
130; there is no failed-task interactive handoff. The process binding owns child
cleanup within its documented limits. This task adds no exception interception,
provider integration or asynchronous scheduler.

The entire argument list must contain at least one complete source/output pair.
All supplied values must be nonempty UTF-8 strings without NUL; output `-` is
rejected because this tool promises named artifacts. Validation completes before
any compiler starts. File existence, aliases, permissions and compilation are
checked by each actual compiler, not all preflighted by the wrapper.

The batch is not a transaction. If the first file succeeds and the second fails,
the first artifact remains, the second destination follows Fino's existing
atomic-output rules, and later compilers do not start. Earlier macro effects
remain. Repeated paths/pairs deliberately compile again, and repeated output
names can replace earlier artifacts. There are no retries, caching, rollback or
implicit dependency ordering beyond the supplied sequence.

## Delivery and verification

Compiling `build.fnl` itself produces an ordinary Lua module usable by Fino after
relocation/source removal. It still requires the host's `fino.process` module;
it is not a standalone process library for ordinary Lua. Generated target modules
carry their own dependencies: compiling them does not bundle those dependencies,
the Fennel compiler, host modules, data files or a prepared-package receipt.
The reporting example above supplies both Fennel modules explicitly and runs
through Fino's embedded CLI loaders. For ordinary Lua, also carry the CLI adapter,
pinned parser engine and notices in the [complete report tree](reporting.md).
The existing schema
preparation recipe remains responsible for its pinned dependency tree/licenses.

`tests/build_pty.py` uses the real three schema consumer inputs and unchanged
emitted-Lua dependency export, executes the generated schema command from another
cwd, and checks a compile-time message exactly once. It also verifies inert
listing/help with a broken module, literal paths, live identity/help/source,
success/failure distinctions, previous artifacts and skipped later work, request
validation, spawn failures, typed SIGINT, embedding reuse and relocated emitted
tool code. This fixture does not change the schema preparation entry point or
provide a new package resolver. Full-gate evidence is in [progress.md](progress.md).
