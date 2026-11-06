# Executable Fennel projects — FL1 contract

Selected November 6, 2026. File selection, runtime loading, CLI queries/tasks,
explicit project modes, examples and public embedding are complete and verified.
FL1 is accepted after all 38 current gate commands: 148 Rust tests plus one
rustdoc example, 31 PTY suites, two probes and strict Rust checks. See
[progress](progress.md) for fresh results and limits.
The existing [TOML project API](projects.md) remains supported and data-only.
The earlier [assessment](project-config.md) established ordinary closures/metadata
and the distinction between configuration effects and task calls.

## One executable project form

A `fino.fnl` returns exactly one plain table:

```fennel
{:version 1
 :paths ["src"]
 :tasks {:hello {:description "Return a greeting workspace."
                 :args ["NAME"]
                 :run (fn [name]
                        "Return data without printing."
                        {:message (.. "Hello, " name)})}
         :check {:description "Check formatting, then strict Clippy."
                 :args ["CARGO" "ROOT"]
                 :run (fn [cargo root]
                        ;; Load optional tools only when this task is called.
                        ((. (require :fino_dev) :run) cargo root))}}}
```

This is illustrative schema syntax, not an executable example with fino_dev
already supplied in src. The implementation example will explicitly include the
existing dev module directory in its paths. No special task macro, expression
language, automatic graph, retries or scheduler is introduced.

Use the existing version/path/task-name/description/argument-label validation.
Root keys are version, paths, macro-paths and tasks; defaults match TOML. Each
task descriptor accepts run (an actual function), description (default empty)
and args (default empty dense string array). Reject unknown fields, mixed/sparse
arrays, metatables, invalid metadata, missing/non-function run and extra/nil
config returns. Read raw tables without getters or user iteration/length hooks.
Validate the complete registry before configuring roots or calling any task.

There is one task descriptor form in this first slice: no bare-function shorthand,
module/export alternative, implicit docstring-to-CLI conversion or task argv DSL.
Task descriptors retain the actual functions; no source recompilation, tostring
serialization or hidden wrapper replaces a closure. Public function help/source
metadata remains available through existing runtime services. args are display
labels, with positional strings passed as today and validation owned by tasks.

## What listing and help execute

Loading a Fennel config evaluates its top-level code and Fennel compile-time
macros. `--tasks` and `--task-help` for this format therefore need a Runtime and
may have config effects. The loader **never dispatches task run functions**,
prepares task dependencies, probes executables or runs interactive startup while
listing/helping. Config code can itself call arbitrary functions, including its
own task code; do not eagerly invoke tasks in config setup. A top-level require
can execute a module initializer; keep optional requires inside ordinary task
bodies as illustrated above. Config authors own top-level effects.

Listing uses the validated descriptions/args, in lexical task-name order. Help
identifies the selected config and task function without invoking it. Unknown
task help still evaluates the config, then reports an error. Existing task-help
flag restrictions and informational-output closed-pipe policy stay in force.
That policy does not suppress failures/effects from executable config code.
Global interpreter --help stays independent of project evaluation.

TOML listing/help preserve their stronger existing guarantee: no VM, module
initialization, task bodies, startup or executable/tool availability checks.
Do not describe both formats collectively as static or effect-free.

## Discovery and paths

- Task/list/help discovery walks from caller cwd to the nearest ancestor with
  fino.fnl or fino.toml. An invalid/inaccessible/nonregular nearest candidate is
  an error; do not fall through to a parent project or another format.
- If both names exist at the selected directory, fail before evaluating either.
  Require `--project /path/fino.fnl` or `/path/fino.toml` to choose. Explicit
  directory selection uses the same ambiguity rule and never searches parents.
- An explicit .fnl filename selects Fennel, including a custom filename. Other
  explicit filenames retain existing TOML parsing; this does not add executable
  Lua projects. Select format from the requested filename before resolving file
  symlinks; roots are relative to the resolved target's parent, as with TOML.
- Scripts, inline/stdin modes and REPL launches still discover no project
  automatically. An explicit --project fino.fnl opts those runtime modes into
  config evaluation; --no-init skips REPL startup, not selected project code.
- Before returned paths exist, config imports use the temporary config-file
  root and normal cache/preload/host fallback. Bootstrap helpers must be beside
  the config or use an explicit qualified import. Do not guess src/vendor roots,
  pre-read executable expressions or configure returned paths before validation.
  Existing configured runtime roots/caches remain host state; loading does not
  clear them to fabricate a fresh environment.
- After validation, configure the declared runtime/macro roots using the existing
  loader. Defaults, literal relative paths, missing optional directories, cache/
  preload precedence and separate macro roots retain TOML semantics. Deferred
  task imports and subsequent REPL calls use persistent project roots.
- Never chdir or rewrite Lua/Fennel path strings. Data I/O and explicit task ROOT
  arguments remain caller-relative. Do not add a root project file to this repo,
  convert dev/fino.toml or disturb existing example/test discovery.

## Execution, lifetime and public boundaries

Keep Project::load/discover/tasks data-only TOML APIs compatible. Introduce a
separate file-selection step with no VM/evaluation, then an explicitly
runtime-owned Fennel loading/validation step. Do not silently make the static
Project API execute code. The exact additional Rust type names are an
implementation choice; the ownership/effect split is part of this contract.

Retain the returned config table and task functions in their original VM.
Snapshot validated names/descriptions/labels/path selections for dispatch/help;
retain functions by identity. Later mutations to the original config table do
not implicitly reconfigure roots or replace dispatch entries. Embedding hosts
can inspect the original table/functions and invoke the selected function through
the owning runtime. Reject cross-runtime use clearly rather than transferring
Lua handles. No global/automatic reload cache; a fresh explicit load evaluates
again. Existing require caching remains ordinary Lua behavior.

Load once per CLI invocation and reuse it for validation, query or task dispatch;
never evaluate again to generate help or invoke a task. Config execution gets
empty config argv, without leaking interpreter/task arguments. Restore prior arg
after config load, including failure/interruption. Selected task execution then
uses the existing <task:NAME> argv/positional snapshot contract. Integrate direct
functions into the current protected execution/diagnostics/interruption/output
boundary instead of calling around it with an unguarded Function::call.

Preserve exact return arity, live table/function/userdata identities, closures,
source metadata, native child status, stop-on-failure behavior and earlier effects.
Successful -i and embedding retain actual task returns as workspace/script-results;
no config reload or task replay. Runtime hosts receive an explicit loaded-project
handle for config inspection; a new REPL-global project binding is outside this
first slice. Config/load errors and cooperative interruption follow existing
status 1/130 and typed-error rules, without success handoff or effect rollback.
The CLI owns signal/output setup before evaluating config, including for queries;
drain its Output connection before metadata output and retain it on failure.
Native Lua I/O keeps its existing buffering/error contract: config authors must
check explicit write/flush calls when native output ordering/failures matter.

## Check and compile

`--check fino.fnl` and `--compile fino.fnl` work as ordinary explicit Fennel-source
operations: no runtime config/task evaluation; existing compile-time macro effects
remain explicit. Unrelated source operations still do no automatic discovery.

For this first slice, reject --project selecting a Fennel config together with
--check/--compile **before config evaluation**. Returned macro paths cannot be
known without running it. Preserve explicit TOML project macro-path checking/
compilation unchanged. Do not introduce an implicit static Fennel reader, source
scanner, preflight effect sandbox or new CLI flag to evade that boundary.

## Bounded implementation and acceptance

One milestone, delivered in coherent interval chunks:

1. Contract/source review (this checkpoint), with no loader implementation claimed.
2. File selection plus explicit runtime-owned load/validation/direct invocation
   and focused Rust embedding fixtures. Preserve the public TOML API, typed
   cancellation, original values, argv restoration and module-root lifetimes.
3. CLI query/task/explicit-project integration, a separate Fennel example that
   lazily reuses the existing dev check function, docs and real process/PTY tests.
   Do not rerun the entire acceptance gate from inside that check task.
4. Fresh full current ROADMAP gate plus new applicable suites; only then accept
   FL1. Verified partial slices may merge without claiming milestone completion.

Fixtures must prove task-body counters remain zero during list/help (including
unavailable optional dependencies/tools); config setup effects occur once and
may fail; malformed/ambiguous/nearest selections do not fall back; literal paths,
other-cwd calls and task argv are preserved; plain-table validation invokes no
getters; direct closures retain state/function/table/return identity; no accidental
config run from check/compile; late imports, metadata, -i/public embedding and
real Ctrl-C/error cleanup work. Reuse the existing dev fixture/fake child approach
for status/failure/stop semantics; no live providers or new process subsystem.

JSON/TOML data libraries, release/platform work and D1–D4 remain outside FL1.
At acceptance, stop for the next scope decision and retain schedule settings.

## Implemented embedding slice — FL1-B

`ProjectFile::select(path)` or `discover(directory)` performs filesystem selection
only. `format()` distinguishes Fennel/TOML; `manifest()` is the resolved file.
The existing `Project::load/discover` APIs continue to parse/discover TOML only.
The CLI uses ProjectFile selection, preserves static TOML queries, and loads
Fennel only in its explicit Runtime/output/signal stage.

`file.load_fennel(&runtime)` evaluates/validates Fennel, returns a
`FennelProject` borrowing that Runtime, and restores prior global arg even on
failure/interruption. Config uses ordinary zero-operand file argv/varargs;
it does not synthesize a new arg.n field. Root configuration is a separate
explicit `project.configure()` step after validation. `project.tasks()/task()`
expose frozen display metadata and original function references; `config()`
exposes the original returned table. `project.invoke(name,args)` uses its owning
runtime, so no replacement/cross-VM Runtime parameter is accepted. Hosts still
own one evaluator, output connections and signal policy as for ordinary scripts.

```rust
let runtime = fino::Runtime::new()?;
let file = fino::ProjectFile::select(std::path::Path::new("fino.fnl"))?;
let project = file.load_fennel(&runtime)?;
let task = project.task("hello")?; // metadata/function inspection, no task call
project.configure()?;
let results = project.invoke("hello", &["Ada".into()])?;
```

This Rust fragment is illustrative inside a fallible host function. The API's
rustdoc contains a complete compile-checked example. The separate public host
example admits the actual task returns into the REPL:

```sh
cargo run --offline --locked --example embed_project -- examples/project-fennel hello Ada
```

The host accepts PROJECT TASK [ARGS...] and deliberately installs no signal
handlers, like embed.rs. Hosts own that policy; the CLI owns its SIGINT handler.
CLI examples and effect distinctions are in [projects](projects.md); actual fresh
verification and acceptance status are in [progress](progress.md).
