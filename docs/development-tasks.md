# Fino's own project tasks

T2 build and test are accepted November 6, 2026 after their fresh full gate.
Check/build/test remain ordinary explicit-CARGO/ROOT functions; the T3 defaults
facade and T4 verify-rust composition are selected next but not implemented.

## T2-B test contract — November 6, 2026

Implemented ordinary `fino_dev.test(CARGO, ROOT)` and `run-test`, selected by the static
`test CARGO ROOT` task. Execute exactly `CARGO test --offline --locked` once with
child cwd ROOT, inherited stdout/stderr and EOF stdin. Existing check/run/build
behavior stays unchanged. Exact arity and both nonempty UTF-8/no-NUL arguments
are validated before process import or effects; no forwarded flags/tool probes,
shell strings, implicit checkout lookup or parent-context changes.

Use the one-command build workspace contract: success, total=1, completed=1/0,
one step named test holding original argv/cwd/result or failure, failed alias on
failure and an inert live describe closure. `test` returns one workspace without
a host summary. `run-test` prints `Tested 1 of 1 step(s).` only on success, returns
the original workspace, or raises normal failure through CLI status 1. This counts
commands, not individual test cases: Cargo owns its actual test counts/output.
Native exit/signal/partial data stays inspectable; interruption stays typed/status
130, with prior effects and no retry or interrupted-workspace retrieval promise.

Help/import/listing remain independent of process/Cargo availability. A real tiny
Cargo fixture must execute a failing test, retain its native exit 101, then pass
after fixing the assertion. Tests never recursively invoke this project's own
test or gate. Compiled module execution still explicitly needs fino.process.
Both build and test passed the fresh full gate; defaults and verify-rust remain
later selected increments. The native Cargo fixture runs a test body that writes
evidence before failing, then succeeds after its assertion is fixed.

```sh
./target/debug/fino --project dev --task-help test
./target/debug/fino --no-init --no-history --project dev -i --task test cargo "$PWD"
```

Test slice verification: tests/development_test.rs and development_test_pty.py
cover exact command, original aliases/status/failure data, inert help/import,
validation-before-effects, native interruption, live -i/embedding, source/help/
completion/inspection, real SIGINT/reaping/terminal recovery, genuinely executed
failing/passing Cargo tests and compiled host dependency. Fresh full gate passed
167 Rust tests plus one rustdoc example, all 35 PTY suites, seven probes and strict
Rust checks. Provenance and a separate top-level own-checkout test task also
passed: 49 commands total, no failures or recursive acceptance calls.

## T2-A build contract — November 6, 2026

The selected build slice implements `fino_dev.build(CARGO, ROOT)` and `run-build` plus a
static `build CARGO ROOT` task. Existing check/run behavior stays unchanged. Test
and the later config-default/verify-rust workflows are not implemented by this
slice. Standard Lua functions/tables and existing fino.process suffice; no new
library algorithm or host API is required.

Build executes exactly `CARGO build --offline --locked --all-targets`, once, with
child cwd ROOT, inherited stdout/stderr and EOF stdin. Validate exactly two
nonempty UTF-8/no-NUL strings before importing process support or starting a
child. No shell, forwarded flags, tool probes, parent cwd/env/arg mutation or
implicit checkout lookup. Existing relative executable/PATH/cwd rules apply.

`build` returns one ordinary workspace without a host summary, using the same
shape as check: success, total=1, completed=1 or 0, one attempted step named build,
failed referencing that same step only on failure, and an inert describe closure.
The step retains the original argv/cwd and process result or failure by identity,
including native exit/signal/partial fields. Describe reads current retained data;
it does not rerun a build. Earlier child output/cache/filesystem effects remain.
`run-build` calls build, prints `Built 1 of 1 step(s).` on success and returns the
same workspace. Normal failure raises its build status/message through CLI status
1; typed interruption remains Interrupted/status 130 with existing process cleanup,
not a returned failure or retry. Interrupted workspace retrieval is not promised.

Import/help/listing must work without Cargo or process initialization. Real Cargo
checks use a tiny external fixture; this project's own gate is never launched by
a task test. Any own-checkout build invocation runs separately at top level.
Source/live/compiled host use still needs fino.process; it is not bundled into
ordinary Lua by compiling this project module.

After building Fino, from the checkout:

```sh
./target/debug/fino --project dev --task-help build
./target/debug/fino --no-init --no-history --project dev -i --task build cargo "$PWD"
```

At the prompt, inspect `(i (. workspace.steps 1 :result))`, `(h workspace.describe)`
or call `(workspace.describe)`. Requiring fino_dev and calling build directly
returns failure data without the task wrapper's raise. The build-only checkpoint left test and full T2 acceptance for T2-B above.

Verification is in tests/development_build.rs and tests/development_build_pty.py:
raw validation/inert import/help, original argv/result/failure identities, wrapper
summary/status, actual typed interruption/recovery, literal executable/cwd/EOF,
real SIGINT/reaping and live REPL recovery, source/help/embedding, a real tiny
Cargo project's all-targets failure/success and compiled module relocation. The
compiled module imports in ordinary Lua but execution still needs fino.process.
The accepted T1 check tests also run; the test slice is described above.

Build slice verification November 6: fresh full gate passed (164 Rust tests plus
one rustdoc example, 34 PTY suites, seven probes and strict Rust checks), together
with provenance reconstruction and a separate top-level own-checkout build task:
48 commands total. No failed check. That build-only checkpoint did not accept
T2; its test slice and combined verification follow in T2-B above.

## Completed T1 check workflow

Status, November 5, 2026: first task complete. Its own-project invocation and
fresh full gate passed: 132 Rust tests, 28 PTY suites, parser probe and strict
Rust checks. [progress.md](progress.md) records the actual checks and handoff.
The November 5 queue put this project-automation slice before C2/C3. Existing examples already prove task discovery and ordinary-function
composition; T1 makes those facilities useful for developing Fino itself.

## First task and explicit project selection

Start with one `check` task: formatting validation followed by strict Clippy.
Both commands already belong to the project's verification gate:

```text
CARGO fmt --check
CARGO clippy --offline --locked --all-targets -- -D warnings
```

Use the supplied Cargo executable as one literal argv element. No shell, command
string, argument splitting, extra forwarded flags or automatic dependency fetch.
Do not initially wrap tests, all PTY suites, documentation or the whole gate.
The build command remains available directly through Cargo; a separate build
task is not needed to prove this first slice.

The manifest lives at `dev/fino.toml` and its ordinary module at
`dev/fino_dev.fnl`. No root manifest: nearest-ancestor discovery currently walks
upward, so adding one at the checkout root would change existing no-project
behavior in the root, tests and examples. A manifest below `dev/` does not affect
its siblings or ancestors. Existing `examples/project/fino.toml` stays unchanged.
Use explicit selection from the root or another cwd.

The [manifest](../dev/fino.toml) selects [fino_dev.run](../dev/fino_dev.fnl):

```toml
version = 1
paths = ["."]

[tasks.check]
module = "fino_dev"
function = "run"
description = "Check formatting, then strict Clippy; stop on first failure."
args = ["CARGO", "ROOT"]
```

After building Fino, run from the checkout:

```sh
./target/debug/fino --project dev --tasks
./target/debug/fino --project dev --task-help check
./target/debug/fino --no-init --no-history --project dev -i --task check cargo "$PWD"
```

At the REPL after success:

```fennel
workspace.completed                   ; 2
(i (. workspace.steps 1 :result))
(h workspace.describe)
(= workspace (. script-results 1))     ; true
(local dev (require :fino_dev))
(h dev.check)
(s dev.check)
(workspace.describe)
```

To inspect a failure instead of raising through the task wrapper, call
`dev.check` directly with your Cargo executable and project root. The returned
workspace retains the failed step's code/signal or operational failure, even
though a failed task invocation uses the interpreter's normal status 1.
From another cwd, supply absolute paths to Fino, the dev project and ROOT.

All interpreter options precede `--task check`. The task takes exactly two
positional strings, `CARGO ROOT`, not a new options/subcommand grammar. Static
argument labels are documentation; the function performs actual validation.
`--task-help check` is the help path; a later `--help` token remains a task arg.

## Functions, paths and side effects

Expose `fino_dev.check(cargo, root)` and `fino_dev.run(cargo, root)` as ordinary
documented Fennel functions. The first is reusable execution; the second is a
thin task presentation/failure policy. Call them through require in a script,
REPL or embedding host as well as through task metadata. Importing the module
must not start processes, inspect environment/files or print. Require the host
process module only inside execution, so static listing/help and importing
unused definitions do not depend on Cargo or process availability.

Validate exact arity and both nonempty UTF-8 strings without NUL before the first
child starts. Do not mutate `arg`, cwd, environment or module paths. Check path/
executable existence through the actual process operation rather than an extra
preflight that could race or hide native errors. A nonexistent root/executable
is an operational failure; malformed API input raises before effects.

`root` is the child cwd. Relative roots resolve from caller cwd; use an absolute
root for invocation outside the checkout. Manifest selection supplies module
paths, not an implicit data/build cwd. A bare Cargo name resolves through the
child's PATH; a path with separators resolves against the effective child cwd,
following the existing process contract. No implicit lookup of the checkout,
current executable, git root or Cargo environment is needed. Normal Cargo
configuration/environment and build caches remain its responsibility; offline
and locked flags do not make Cargo or its build scripts a sandbox.

## Output, results and failure

Use existing `fino.process.run` with explicit child cwd and both stdout/stderr
set to `inherit`. The child output remains visible while checking a project,
without bounded-capture overflow or a second copy printed later. Inherited
streams bypass Fino's Output router/pager and are nil on retained process
results; do not promise captured logs or ordering against buffered host output.
Child stdin stays EOF. No terminal handoff or interactive child support.

`check` returns one ordinary mutable workspace, without host summary printing:

| Field | Selected meaning |
| --- | --- |
| `success` | True only when both commands returned successful results |
| `total` | 2 planned steps |
| `completed` | Number of successful steps before return |
| `steps` | Ordered attempted steps; never-attempted work is absent |
| `failed` | Absent on success; otherwise the same failed step table in `steps` |
| `describe` | Documented closure returning current status text without I/O |

A step contains `name` (`format` or `clippy`), literal `argv`, `cwd`, and the
actual `result` or `failure` table returned by the process API. Preserve table
identity and native code/signal/partial-result fields; do not synthesize stderr
for inherited streams. A formatting failure prevents Clippy. No retries,
rollback, deduplication or generic configurable workflow/command-plan engine.
Earlier output and filesystem/build-cache effects remain after failure.

Use ordinary explicit calls and control flow for the two steps. The workspace
is useful data, not an opaque task handle or a separate scheduling abstraction.
Changing it later does not rerun a child. `describe` reads current retained fields
without executing commands, and inspection/help/completion must be inert.

`run` calls `check`, prints one short summary on success and returns the same
workspace. On failure it raises with the failed step/status or operational error
message. The CLI therefore uses its existing status 1 for task failures, while
the actual child code/signal remains on the reusable workspace. Do not call
`os.exit` or change the interpreter to pass arbitrary child codes through.
Call `check` directly to inspect failure data without the task wrapper's raise.

Interruption propagates the existing typed Interrupted error and CLI status 130;
it is not converted into a failed workspace, normal exit or retry. Existing child
process-group cleanup/reaping limits apply. Prior output/effects remain; no new
promise of retrieving a workspace from an interrupted evaluation. Embedding hosts
retain their existing responsibility for output descriptors and signal policy.

## Reuse and delivery decision

Reuse the implemented project loader/static metadata, ordinary Fennel functions
and `fino.process` host binding. Standard Lua table/control-flow facilities are
sufficient for two explicit calls; no new library algorithm needs replacing.
The existing process-library choice already records why Lua's command-string
I/O and deferred native/event-loop packages do not supply its argv/cancellation
contract. T1 needs no additional host primitive, parser, dependency or task-runner
package. If implementation uncovers a missing utility, assess existing Lua
facilities/packages before proposing a replacement.

The module remains project-owned, not a bundled standard library. Emitted Lua
can load through ordinary paths but still needs the host's `fino.process` when
called; compiling it does not turn it into a standalone ordinary-Lua process
implementation or bundle dependencies.

## Verification

`tests/development_tasks.rs` covers inert import/validation/help, exact commands,
original result/failure identity, wrapper policy, typed interruption and
ancestor discovery. `tests/development_tasks_pty.py` uses actual process/PTY and
embedding boundaries, executable fixtures, a real tiny Cargo project and
source-free relocated emitted Lua. Run the new process suite after building all
targets, or use the full roadmap gate. Acceptance requires these checks:

- Verify static listing/help and inert import with absent/broken process/Cargo
  dependencies; invalid arity/types must fail before a child starts.
- Use an executable fixture to record exact argv/cwd/order, observe inherited
  output and EOF stdin, and provide distinct exits/spawn failures. Assert actual
  result identity, skipped later steps and retained earlier effects.
- Exercise real Cargo on a small fixture project in an external process test,
  with formatting failure and a clean success. Do not invoke this project's
  complete checks recursively inside its Rust tests or a task's own test body.
- Test other-cwd paths with spaces/Unicode, direct require/calls, -i and embedding,
  live workspace help/source/completion/inspection, and interruption/recovery
  through the already owned process boundary. Verify generated module loading
  separately from the source-only help metadata.
- Run the full current roadmap gate outside the task under test. Keep gate/build
  operations serial; no concurrent Cargo or overlapping interval operations.

This is the first bounded project-owned check workflow, not a replacement for
the full verification gate or a generic task engine. C2/C3/deferred tracks do
not begin as part of this implementation.
