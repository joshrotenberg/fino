# Fino's own project tasks

T2 build and test are accepted November 6, 2026 after their fresh full gate.
Check/build/test remain ordinary explicit-CARGO/ROOT functions. The opt-in T3
defaults facade and serial Rust verification tasks are implemented below.

## T4-B project-task integration — November 6, 2026

T4 and the selected T2–T4 queue are accepted. Fresh verification passed the full
51-command roadmap gate, provenance reconstruction and a separate top-level own
workflow from another cwd: 53 successful commands, 176 Rust tests plus rustdoc,
all 38 PTY suites, eight probes and strict Rust checks. Pause the saved cadence
for the next human scope decision; no broader roadmap phase starts automatically.

Both project forms now expose `verify-rust`, delegating the same ordinary
run-verify-rust wrapper without adding graph/dependency machinery. The static
task takes exactly CARGO ROOT; the opt-in Fennel closure uses the unchanged
zero/one/two override helper and captured cargo/checkout defaults. Listing/help
does not import the dev module, dispatch task bodies or probe executables.
All prior functions/tasks/defaults retain their existing behavior; no core or
process API changed.

```sh
./target/debug/fino --project dev/fennel --task-help verify-rust
./target/debug/fino --project dev/fennel -i --task verify-rust
./target/debug/fino --project dev --task verify-rust cargo "$PWD"
```

After successful -i, workspace is the same aggregate as script-results[1].
Inspect workspace.workspaces for the original check/test/build values; changing
a nested workspace is visible to its own describe closure. Task failures raise
normally and do not enter -i. To inspect failure data, call the ordinary
verify-rust function directly as in the T4-A example below.

tests/development_verify_tasks_pty.py covers both task forms, poisoned optional
module/tool queries, exact statuses/stop effects, original CLI/public-host live
aggregates, help/source/completion/inspection and real task SIGINT/reaping.
A real temporary Cargo crate passes fmt/Clippy, executes a failing test body,
retains native 101 and earlier check data, and skips build. After fixing that
assertion, both task forms complete all four commands. Existing Rust/default
fixtures extend exact registry/delegate maps for the fourth task while preserving
old check/test/build assertions. Final acceptance evidence and counts are in the
progress log. This Rust workflow does not run the full PTY/codec gate.

## T4-A serial Rust verification contract — November 6, 2026

The selected contract exports ordinary `fino_dev.verify-rust(CARGO, ROOT)` and a thin
`run-verify-rust(CARGO, ROOT)` wrapper. Both accept exactly two nonempty UTF-8
strings without NUL, using existing validation before process imports/effects.
Compose the existing lexical `check`, `test` and `build` functions, in that order,
with ordinary explicit calls. The check function itself runs fmt then Clippy, so
full success attempts four child commands across three workflows. No wrapper calls
inside composition: no per-workflow host summaries or duplicate child output.
Child cwd, literal argv, inherited streams and EOF stdin retain existing rules.
Do not mutate parent argv/cwd/env, probe tools or add flags/dependency machinery.

`verify-rust` returns exactly one ordinary mutable aggregate without a host
summary, including when an attempted workflow returns ordinary failure data:

| Field | Selected meaning |
| --- | --- |
| `success` | True only when check, test and build succeed |
| `total` | 3 planned workflows, not child commands or Rust test cases |
| `completed` | Successful workflows before return, from 0 through 3 |
| `workspaces` | Ordered attempted original workspace tables: check, test, build; unattempted work is absent |
| `failed` | Absent on success; otherwise the original failed workspace in `workspaces` |
| `failed-name` | Absent on success; otherwise `check`, `test` or `build` |
| `describe` | Ordinary documented closure describing current retained data without I/O |

No copied step/result/workspace tables. For a failed test, `aggregate.failed`
aliases `aggregate.workspaces[2]`; its `failed.result` or `failed.failure` retains
native code/signal/partial fields. Completed check data/effects stay present;
build is not attempted. Check failure similarly prevents test/build (and existing
check semantics skip Clippy after fmt failure). Build failure retains both earlier
workspaces. Aggregate/workspace fields stay editable; changing them never reruns
a command. The original describe helper reads the current aggregate and failed
workspace's own describe helper. Malicious replacement helpers remain ordinary
user code, not a sandbox promise.

Success description: `Verified 3 of 3 Rust workflow(s).` Failure description:
`Rust verification stopped at NAME (N of 3 workflow(s) completed): DETAIL`, where
DETAIL comes from the retained failed workspace and preserves native status text.
The wrapper calls `verify-rust`, prints exactly that one success summary and
returns the same aggregate, or raises an ordinary failure through CLI status 1.
Direct calls retain failure data; no arbitrary native-exit-code passthrough or
os.exit. Unexpected error objects and actual typed interruption propagate without
catch/retry; interruption remains status 130 under existing protected execution.
Prior effects remain; an interrupted aggregate retrieval/registry is not added.

Import/help/source/inspection of definitions must remain independent of process
initialization and Cargo availability. Standard Lua/Fennel tables, lexical calls
and existing process/metadata support suffice; no package or new host API is
needed. This is Rust verification only, not the PTY/codec/documentation acceptance
gate. Meaningful function/mock/real-process fixtures must never recursively run
this checkout's Cargo tests/gate. Any actual own-checkout workflow runs separately
at top level after checks, with no overlap.

Historical scope of the first slice: implement/export the two functions and verify their
data/output/error/native boundary through require, script, REPL and public host
calls. That checkpoint left static/default-facade task wiring, real
task/interaction evidence and the fresh full roadmap gate for T4-B above. Selected
metadata is `verify-rust CARGO ROOT` in dev/fino.toml and the established optional
zero/one/two override closure in dev/fennel/fino.fnl; neither was shipped by that
function-only slice. No scheduler/graph/parallel/retry/command-plan abstraction.

The two functions are now implemented in the project-owned module. Existing
check/run/build/run-build/test/run-test definitions remain byte-identical; there
are no production Rust or project-loader changes. Scripts and REPL calls can
select `--project dev` for ordinary module paths, then use:

```fennel
(local dev (require :fino_dev))
(local aggregate (dev.verify-rust :cargo "."))
(aggregate.describe)
;; On normal failure, inspect aggregate.failed.failed.result or .failure.
```

This runs Cargo against the explicitly supplied child root. The aggregate is a
live value, while `run-verify-rust` is the summary/raise convenience function.
The first slice left manifest wiring for T4-B above. Focused function tests are in
tests/development_verify.rs and tests/development_verify_pty.py: original live
workspaces/native aliases, all command failure cutoffs, exact process boundary,
script/public-host REPL help/source/completion/inspection, real SIGINT/terminal
recovery and relocated compiled use with an explicit host process dependency.
Those function checks alone do not substitute for task integration and the full gate.

## T3-B opt-in defaults facade — November 6, 2026

T3 accepted after a fresh 49-command roadmap gate, provenance reconstruction and
a separate own-checkout default check from another cwd: 51 successful commands.
The gate passed 172 Rust tests plus one rustdoc example, all 36 PTY suites, eight
probes and strict Rust checks. The later T4 integration is documented above.

`dev/fennel/fino.fnl` now supplies the T3-A contract: ordinary documented
check/test/build closures with zero/one/two literal override arguments. Persistent
module paths select the original dev functions; setup captures the canonical
checkout root and literal cargo name, without task imports, tools or data I/O.
The explicit `dev/fino.toml` and all six `fino_dev` functions stay byte-identical.
No Rust/runtime/project-loader changes are required.

```sh
./target/debug/fino --project dev/fennel --tasks
./target/debug/fino --project dev/fennel --task-help test
./target/debug/fino --project dev/fennel --task test
./target/debug/fino --project dev/fennel -i --task build /absolute/path/to/cargo
./target/debug/fino --project dev/fennel --task check cargo /another/project
```

From another cwd, select the facade with an absolute path; omitted ROOT still
selects its resolved checkout. Explicit relative ROOT stays caller-relative.
Renamed file/directory symlinks retain target-root defaults. All outputs/statuses
and actual live workspaces come from the existing wrappers; inspect workspace,
script-results, original native step results or workspace.describe after success.
Requiring fino_dev still offers its explicit reusable functions for failure data.

Verification is in tests/development_defaults.rs and
tests/development_defaults_pty.py, alongside the earlier context proof. These
exercise actual facade functions, exact delegate return/closure identities and
nil/false arity, strict validation/lazy metadata, actual native interruption and
recovery, default/override literal process boundaries, failure/status/stop effects,
symlink roots and CLI/public-host REPL completion/help/source/inspection. The real
CLI SIGINT fixture verifies status 130 and child reaping; protected retained
function recovery is verified separately in Rust. No task fixture runs this
checkout's Cargo gate recursively. Final milestone verification is recorded in
the progress log; defaults do not add a graph engine or complete-gate task.

## T3-A defaults contract and config-context proof — November 6, 2026

Historical context checkpoint: contract/context proof was complete before the
facade implementation above. It shipped no default task/project behavior itself.

Put the opt-in facade at `dev/fennel/fino.fnl`, keeping `dev/fino.toml` and its
explicit `CARGO ROOT` functions unchanged. Export `check`, `test` and `build` task
descriptors containing ordinary documented closures. Each lazily calls the same
project-owned `fino_dev.run`, `run-test` or `run-build` wrapper. Declare `paths`
as `[".."]` so these imports resolve to the original checkout's `dev/` module,
even when an overridden child ROOT selects a different project. Do not add a
root manifest, convert examples/manifests or add a separate task/module system.

### Default and override arguments

Select optional arguments by actual vararg count, not truthiness or a new parser:

| Supplied positional arguments | Effective CARGO | Effective ROOT |
| --- | --- | --- |
| None | Literal `cargo` | Captured checkout root |
| `CARGO` | That one literal string | Captured checkout root |
| `CARGO ROOT` | That literal first string | That literal second string |

Reject more than two arguments before importing `fino_dev`. Explicit nil/false,
empty, invalid UTF-8 or NUL arguments are invalid, never requests for defaults;
the existing underlying function validates both selected values before process
import/execution. There is no ROOT-only shorthand or arbitrary flag forwarding.
Use display metadata `args = ["[CARGO]", "[ROOT]"]` and descriptions/docstrings
that explain nested optionality: ROOT requires CARGO. These are help labels,
not syntax interpreted by the runner. `--help` after `--task` stays a literal
CARGO argument, not a help request. Use `--task-help` for metadata.

The literal `cargo` name is captured without PATH/environment/file/tool probes
at config load. Native process lookup happens only on task execution. An explicit
relative ROOT resolves against caller cwd, and a CARGO path with separators
resolves against the effective child ROOT, per the existing process contract.
Do not rebase overrides to the config, shell-split strings or mutate parent cwd,
environment, argv or module roots from a task closure.

### Capturing the checkout root

`ProjectFile::from_file` canonicalizes the selected manifest before
`ProjectFile::load_fennel` passes that absolute path to `run_file_with_language`.
The latter uses the supplied path as config `arg[0]`; this project-loading path
therefore gives the canonical target filename. This is specific to the project
loader: ordinary `run_file` can retain its supplied filename spelling in arg[0].
Do not generalize the project observation into a new script argv contract.

At top level, capture that string and derive the ancestor three levels above the
file: CHECKOUT/dev/fennel/fino.fnl -> CHECKOUT. On this supported Unix process
host, standard Lua string matching suffices; `/` is the separator, while a
backslash is an ordinary filename character. The tested recipe is:

```fennel
;; Context recipe used by the facade; not a general path library.
(local config-file (. arg 0))
(local checkout-root
  (assert (string.match config-file "^(.*)/[^/]+/[^/]+/[^/]+$")
          "expected the nested development config layout"))
```

This is a project-owned recipe for the fixed nested layout, not a general path
library, Windows support claim or implicit Git-root lookup. Canonicalization
already handles selected file/directory symlinks and `.`/`..`; filenames with
spaces, Unicode, percent/question marks and literal backslashes stay intact.
A renamed config symlink captures the target checkout, not the symlink parent.
Moving/copying the whole checkout preserves the layout; copying only this facade
without its module/tree is not standalone distribution.

Capture root/tool strings in ordinary lexical closures during setup; do not read
global `arg[0]` when a task later runs. Loading restores the previous global arg
table, and task invocation installs `<task:NAME>` argv. A captured config arg
table itself survives restoration, but production closures need only its original
filename/root strings. Config setup has zero varargs and no positive numeric argv entries;
unlike task argv, it has no `n` field. Hosts still own their existing global/module
caches; no new project context global, reload/cache scheme or registry is needed.

### Output, failure and query ownership

The facade delegates the underlying wrapper's exact workspace and summary without
copying, aggregating or printing a second summary. Child stdout/stderr stay
inherited, stdin stays EOF, and all actual result/failure/closure aliases remain
live. Expected command failures raise status 1 through existing wrapper policy;
actual child code/signal remains on a direct underlying-function workspace.
Typed interruption remains status 130 with existing reaping/prior-effect semantics.
No retry, rollback or interrupted-result retrieval is added. Direct reusable
`fino_dev.check/test/build(CARGO, ROOT)` remain available through the same declared
module path for failure-data inspection from scripts, REPL and embedding hosts.

Setup performs only the normal executable config load and string/closure/table
construction. It does not require `fino_dev`, call task bodies, prepare optional
dependencies, probe Cargo/process executables, run startup or change data cwd.
The host's built-in `fino.process` table is already registered by Runtime::new;
the promise is no task-level import/call during queries, not a new lazy native
module installation guarantee. Fennel top-level code/macros retain their explicit
effect policy. Static TOML queries retain their existing VM-free behavior.

T3-A evidence: `tests/development_defaults_context.rs` proves canonical target
paths, original arg restoration, closure/captured-table/live return identities,
literal task args and exact nil/false arity after replacement/repeated calls.
`tests/development_defaults_context_probe.py` uses a temporary config fixture,
not a development facade: 32 real process cases prove other-cwd absolute/relative
selection, renamed file/directory symlinks, nearest discovery, inert queries with
an unavailable dependency/Cargo, unchanged caller-relative data I/O and live -i
context. The fixtures use no Cargo subprocesses and no new runtime API. Actual
facade default/override validation, delegation/output/status/cancellation and
metadata/live identity checks were left for T3-B above. T3 acceptance requires
the fresh complete roadmap gate, separately from this context-only evidence.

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
