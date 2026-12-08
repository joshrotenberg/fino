# Fennel prototype roadmap

This document records the earlier Fennel prototype. See the [Fino runtime plan](docs/runtime-plan.md) and the [current implementation](README.md) for active work.

Build a task runner and general-purpose Lisp tooling platform powered by Lua.
Project automation is the first product priority: discover, run, compose and debug
useful build/check/generation tasks. The IEx-like REPL is the development surface
for those real tools, alongside scripts and an embeddable Rust runtime. Tasks are
ordinary Fennel/Lua functions, reusable as modules and callable interactively.
Reuse Lua's libraries wherever practical instead of rebuilding their capabilities.

On October 22, 2026 the user selected Babashka as the general product model.
The October 20–21 foundation and runner milestones below remain completed history.
Implementation evidence and handoffs live in [docs/progress.md](docs/progress.md).
Later direct user instructions take precedence over this document. On October 22,
the user selected **Fino** as the product name and `fino` as the command name.
The Cargo package, Rust library and executable are now named `fino`; the checkout
path remains `fennel-repl-spike`. The rename passed the full gate on October 22. On October
22 the user resumed implementation at a 30-minute cadence, one chunk per interval.
On November 5 the user resumed that cadence and clarified the priority:
**task runner first, ordinary functions, reuse Lua libraries wherever possible**.
The current execution queue below supersedes older next-item instructions.
On November 5 the user selected the interval Git workflow: branch, work/verify,
commit, merge into main, then push. The private repository is
github.com/joshrotenberg/fino; the checkout remains at its existing path.
See the interval Git policy below.

## Product model

Babashka's useful reference points are a readily available Lisp for scripting,
convenient libraries, project configuration/tasks and easy installation. See its
[project goals](https://github.com/babashka/babashka#introduction) and
[project/task documentation](https://book.babashka.org/). These are design
references, not claims of feature parity or a commitment to reproduce its APIs.

Our corresponding model is:

- Project automation is the primary daily-use test. Prefer friction encountered
  running real build/check tasks over standalone feature demos or feature parity.
- Tasks remain ordinary documented functions. Keep the manifest a small static
  discovery/path/help layer; use normal calls, arguments and return values for
  composition rather than a task-only language or implicit dependency engine.
- Fennel is the primary interactive language; Lua is the execution and library
  ecosystem. Keep normal Fennel/Lua semantics and ordinary code as the composition
  mechanism. A command should be able to grow into a module or application.
- The REPL is a development surface for real tools: completion, help, source,
  inspection and live returned handles make the running program explorable.
- A useful base toolbox should remove demonstrated task/script friction. First
  inspect standard Lua facilities and existing Lua libraries; record compatibility,
  maintenance, license and delivery tradeoffs before writing a replacement. Add
  thin adapters only for a concrete integration need. Use Rust host bindings where
  runtime ownership, cancellation or OS integration requires them; keep library
  algorithms in reusable Lua packages when a suitable implementation exists.
- Preserve explicit script modes, clean stdout/stderr, meaningful exit statuses,
  shell composition and fast startup. Measure startup/footprint on representative
  commands before making numerical performance promises.
- Keep the core embeddable and general-purpose. Agent libraries are optional
  consumers, alongside build tools, data tools and application-specific modules.

### Lua ecosystem access is a product workstream

The ambition is broad access to Lua's ecosystem. The current VM is vendored Lua
5.4, so compatibility has to be established rather than assumed:

| Library kind | Current position | Path forward |
| --- | --- | --- |
| Fennel and compatible pure-Lua modules | Ordinary require, sibling lookup and host paths already work | Exercise representative real packages and document their required globals/versions |
| Lua C modules | Native loading is currently disabled | Decide matching Lua ABI, platform/architecture builds, distribution and loader policy under D2 |
| Event-loop/asynchronous libraries | No general loop ownership/progression contract while the terminal waits | Design scheduling, cancellation, callback admission and teardown under D2 |
| LuaJIT- or other Lua-version-specific libraries | No blanket compatibility guarantee from the Lua 5.4 host | Qualify individually; choose an explicit boundary if a different runtime is required |

The earlier [wrapper spike](docs/agent-plugin-spike.md) demonstrates this gap:
module import worked, while construction needed a compatible luv and loop model.
Its installed-library/provider observations are historical evidence, not a fresh
compatibility check. Do not advertise the full ecosystem as already supported or
enable C loading as a shortcut. Native/event-loop implementation remains deferred
until explicitly reopened; planning this direction does not reopen D2 by itself.

### Concrete reference: bb-playground

Use the user's [bb-playground](https://github.com/joshrotenberg/bb-playground)
as the concrete capability/workflow target where it fits Fennel/Lua. Reviewed the
local checkout at commit `f1ea9ea3b10367debab180491875364d97cf75e9` on October 22,
2026: the 18-level README tour, root/script task configuration, module layout and
selected verification/script-loading tests. The checkout was clean; its tasks
were not executed and its sources were not modified. This is a reference snapshot,
not new verification of Babashka's installed versions or platform behavior.

| Tour level / capability | Fennel target | Milestone / present state |
| --- | --- | --- |
| 1 — Task basics and discovery | List documented functions/tasks and invoke them predictably | P3 first slice complete: data-only fino.toml, --tasks/--task-help, explicit --task and ordinary exports |
| 2 — Args, dependencies, returned values | Serial task composition with real values, explicit args and useful failures | Task args/live returns and serial composition with ordinary calls verified; stop-on-failure retains prior effects; no metadata graph engine |
| 3 — Requires, hooks and composition | Module-based task functions with explicit initialization and lifecycle hooks | P3; existing require/startup behavior must remain clear |
| 4 — Shell/process capture and pipelines | An argv-oriented process library with cwd/env/stdio/status/cancellation | P2 capture, explicit inherited output and compiler consumer verified; pipelines/interactive stdin remain later work |
| 5 — Incremental work | Filesystem/mtime helpers and explicit rebuild decisions | P2/P3; polling or watcher support needs its own increment |
| 6 — Parallel tasks | Bounded scheduling with explicit result/error/cancellation and output behavior | Later P3/P4 design; Lua VM ownership remains on one evaluator thread |
| 7 — CLI parsing and direct function invocation | Reusable option parsing/coercion and callable module functions | P2/P3; avoid task-only functions that cannot be developed at the REPL |
| 8 — Tests, errors, status and environment | Fennel/Lua test recipes, fixture checks and predictable exit/status contracts | P1/P2; runner diagnostics/status already work, a language-level test toolkit is not bundled |
| 9 — Local/external dependencies, other runtimes, watchers | Project paths/prepared libraries, versioned dependency recipes and qualified watchers | Manifest-relative local/macro roots and optional pinned schema export work; remote resolution/watchers remain planned; no JVM bridge target |
| 10 — Rust pods | Discoverable native capabilities and possibly a process-based extension boundary | Rust userdata/help/inspection already work; external plugin transport is a later design, not a promised pod protocol |
| 11 — Formatting, linting, tests and verification | One documented verification entry point; examples/docs stay executable and consistent | P1/P5; --check is syntax/compilation validation, not a formatter or full linter |
| 12 — nREPL and live application patching | Optional connected development using the existing evaluation/metadata boundary | D3 remains deferred; Lua rebinding/old-reference behavior is not Clojure Var replacement |
| 13 — Task CLI metadata, subcommands and shell completion | Help and command discovery from reusable function/task descriptions | Static task metadata/help/listing implemented with explicit flags; REPL completion exists; shell completion/subcommands remain planned |
| 14 — Packaging and dynamic-import caveats | Artifacts verified outside the project, with explicit dependency contents | P5; --compile/-o emit Lua only, not a dependency bundle; future bundling must account for dynamic requires/assets |
| 15 — Standalone scripts and safe library loading | Scripts work from other cwd/PATH and functions load without running the CLI entry | Report module/entry separation and data-only opt-in project discovery verified; broader distribution work remains |
| 16 — Built-in libraries | A curated toolbox plus ordinary ecosystem packages: data formats, logging, templates and useful utilities as needed | P2/P4; choose a few valuable libraries first, not blanket bundling of every example |
| 17 — One-liners, streams, preloads and readers | Composable text/data pipelines and explicit preload/config semantics | P1/P2/P3; inline/stdin/REPL startup exist, streaming data modes are separate future work |
| 18 — Signals, FFI, SQL, TUI and browser libraries | Qualified optional integrations with process/terminal cleanup and platform evidence | P4/P5; cancellation and compiler pipe errors exist, general native/async support still depends on D2 |

Adopt the reference's progression from a small expression to ordinary modules,
and its self-checking examples. Keep a small Fennel capability tour alongside
real tools as features land, rather than marking planned features implemented.
Each adopted workflow should have a runnable fixture and a known limitation.

Specific lessons to carry into acceptance criteria:

- Test standalone invocation from the project root, another cwd and PATH, and
  loading a tool's module without invoking its command entry. Do not make `require`
  of a library launch a command; a separate module/entry script is a valid start.
- Keep task listing/docs usable when an optional dependency cannot load. Load
  optional native/process capabilities on demand, so one missing package does not
  break unrelated tasks. Produce docs from static metadata where possible.
- Specify task/file/subcommand name precedence and case-insensitive path behavior
  before adding task dispatch. Make captured/streamed process output and concurrent
  line emission explicit; preserve actual exit status and cancellation.
- Exercise real pipelines and early downstream closure for general script output;
  the compiler's existing broken-pipe check does not establish this for every
  print/write path. Test packaged artifacts in isolation, including dynamic imports.
- Keep language-specific syntax local to its ecosystem. Do not import JVM classes,
  EDN reader conditionals, core.async semantics or a Clojure task syntax as core
  Fennel requirements. Reuse Lua libraries and the host's explicit ownership model.
- Review CLI names against the complete scripting/development workflow before
  stabilizing them. Existing flags are not compatibility constraints during this
  unpublished phase; prefer a deliberate interface over copying individual flags.

### Project file and data formats — November 6 selection

The user requested an evaluation of fino.fnl, correcting the initial fino.lua
suggestion, as a Babashka-like project entry point. The bounded
[assessment](docs/project-config.md) and explicit temporary-script probe show
that ordinary functions, closures, metadata and live configuration values work
with the existing interpreter. Top-level config effects also run; task bodies
can stay deferred. No loader/discovery/default-format change was made.
On November 6 the user selected actual fino.fnl project loading and resumed the
30-minute cadence. The [FL1 contract](docs/fennel-project-loading.md) now defines
precedence, paths, evaluation/effect timing, optional imports, lifetime and
embedding boundaries. Its embedding loader and CLI integration are implemented;
FL1 is accepted after the fresh full gate below. Preserve the static TOML API and ordinary tasks.

The user also reaffirmed general JSON and TOML support. Data-format libraries
remain reusable task/script/REPL capabilities regardless of the project-file
syntax. JSON and TL1 general TOML support are complete, each reusing a pinned
Lua implementation with documented policies. Rust-side project TOML parsing
remains separate from the public script-level codec. This direction does not
automatically select a package resolver or replace either parser from scratch.

### CLI design review — open before stabilization

The user explicitly reopened all interface choices on October 22. Renames and
behavior changes are allowed when justified; completed milestone behavior is a
baseline to evaluate, not a permanent public compatibility promise. Record each
intentional change and update help, examples and checks together. No CLI behavior
changed in this roadmap pass.

Current recommendation, subject to real-tool evidence:

| Surface | Recommendation / reason | Implementation state |
| --- | --- | --- |
| `-i` | Keep interactive continuation: this matches [Lua's standalone interpreter](https://www.lua.org/manual/5.4/manual.html#7). Add a discoverable `--interactive` spelling; do not take it for streaming merely to match Babashka. | Short form exists; long spelling is proposed |
| `-o, --output FILE` | Keep an explicit artifact destination for compilation; `--output` is already clear. Review whether future artifact-producing commands should share that convention. | Implemented only with `--compile` |
| `-e CODE` | Keep inline evaluation; consider `--eval` and an explicit print-result mode. Distinguish execution, returned-value printing and line processing instead of changing stdout implicitly. | Short form executes without printing returns; additions are proposals |
| Run/check/compile/REPL/tasks | Evaluate explicit command forms as the surface grows, while retaining easy shebang/file invocation. Specify command/file/task collisions before introducing dispatch. | File/script flags plus --tasks/--task-help/--task implemented; bare task names/subcommands remain proposals |
| Text/data streams | Prefer descriptive options or a separate stream command over committing scarce short flags now. Decide whole-input versus per-record execution, formats, bindings, printing, backpressure and pipe failure together. | Planned, no syntax selected |
| Piped input without a source | Reconsider whether this should remain a value-printing REPL or become script execution, as in Lua. Offer explicit ways to select both and test status/output/init differences before changing the default. | Currently a piped REPL; explicit `-` executes one script |

Babashka's [input/output flags](https://book.babashka.org/#input-and-output-flags)
remain useful workflow examples, not reserved names for this product. Review
preload versus executable REPL init, module paths, direct function invocation and
shell completion alongside this interface. Do not infer that new spellings,
subcommands, automatic result printing or stream modes already exist.

### Additional reference: Finocchio's portable libraries

Reviewed the local `finocchio` session and its recent portable-library direction,
not just the older Rust-host/language experiment. Source references:

- [Portable schema API](../../../Documents/Codex.nosync/2026-10-13/finocchio/work/finocchio-schema-toolkit/portable/README.md)
  and [quickstart](../../../Documents/Codex.nosync/2026-10-13/finocchio/work/finocchio-schema-toolkit/portable/QUICKSTART.md),
  toolkit commit `bb0f0441dcf58481c813bef2e3df6ddb4264726d`.
- [Second consumer findings](../../../Documents/Codex.nosync/2026-10-13/finocchio/work/finocchio-contact-import/FINDINGS.md),
  consumer commit `8be8795529700eef09c04f55f7b713c053c2d7a9`.

These are machine-local reference paths, not project dependencies. Read-only
review establishes candidate APIs and lessons, not compatibility verification in
our host. The exported package is a development snapshot, not a published release.
Subsequent qualification on October 22 used an unchanged export of that same pin
in an optional example: [host compatibility evidence](docs/schema-compatibility.md).

Carry these concepts into P1–P4:

- **Ordinary libraries first.** Reuse portable Fennel/emitted Lua through require.
  Evaluate the existing schema package before building another validation system.
  Keep schemas/contracts opt-in; preserve native tables, identity and mutation.
- **Explicit schemas at boundaries.** Records, dense sequences, explicit recursive
  registries and structured problem paths are useful for input/configuration.
  Ordinary functions can enforce cross-field rules; one example need not force a
  new schema form, static type system or language dialect.
- **Exact callback contracts.** Argument/result counts include nil positions;
  callback blame identifies which participant violated the boundary. Argument
  validation precedes implementation effects, result validation follows them;
  failures do not roll back prior effects. Preserve normal multiple returns.
- **Three validation outcomes.** Valid, invalid and incomplete/resource-exhausted
  are distinct. Keep library errors as data with useful paths; render them at the
  presentation boundary. Retain reports for inspection without retaining or
  dumping arbitrary offending input. Do not invent exact source spans from data
  paths or describe limits as a sandbox.
- **Portable delivery and evidence.** Pin package revisions/content, retain licenses
  and prove source/generated-Lua consumers work after relocation. Reuse exports,
  rather than copying private compiler machinery or hand-editing vendored modules.

The bounded compatibility experiment completed October 22. An unchanged local
export in `examples/schema/package` exercises configuration validation, exact
callback nil/return arity, limits, error identity and effects before failure in
Fino's Lua 5.4 host. Source, REPL and relocated emitted-Lua checks passed. It is
a documented optional example, not a bundled standard library or the complete
upstream conformance suite. The upstream checkout was not modified.

The optional `schema_repl` example uses public `form` for known-handle inspection
and explicit metadata for its wrapped function. Protected calls retain original
error values and exact success arity; the upstream formatter supplies explicit
report text. Core uncaught diagnostics still stringify error values; no global
structured-error protocol or implicit retained-error history was added. The CLI's
explicit formatted rethrow points to the presentation site, not a schema data
field's source origin. Inspection/completion do not invoke callbacks/validation.

The older immutable JSON representation, checked declarations, restricted loader
and compiler experiments are separate design options. Revisit null/missing,
empty array/object and large-number policies when selecting JSON facilities;
portable schemas currently add no null sentinel or automatic immutability.
This review does not select a compiler fork, port the older Rust host, merge
projects or reopen deferred agent/native/editor tracks. Fino's cadence was
subsequently resumed explicitly; the Finocchio reference project's schedule is separate.

## Next-phase priorities — task-runner direction clarified November 5, 2026

The completed R/S milestones provide the foundation. Project task workflows now
supply the primary evidence for the scope/order of the later milestones. These are
product priorities, not permission to implement every phase automatically.

### Completed execution queue — audit reliability, November 7, 2026

Josh selected the confirmed audit findings next, starting with CLI signal/output
reliability, and re-enabled the saved 30-minute cadence. The selected queue is
**AR2 -> AR3 -> AR4**. This supersedes the completed onboarding queue's pause.
Implementation remains local/direct, with read-only Claude review through kit
before every merge. Preserve task-runner-first ordinary functions and compatible
Lua-library reuse, and use existing host facilities for demonstrated CLI gaps.

| Order | Increment | Bounded scope |
| --- | --- | --- |
| AR2 | CLI signal/output reliability, audit A1/A2 | Verified output and signal implementation. Checked terminal stdout/best-effort diagnostics, command/plain idle exit130, process-lifetime callback and protected both-TTY frontend scope. Actual unread-pipe, active recovery, mixed-TTY and child-cleanup evidence plus the fresh full gate cover acceptance. Contract and cancellation limits in docs/cli-reliability.md. |
| AR3 | Bounded TOML diagnostics, audit A3 | Verified implementation and full gate. The bounded-errors-5 derived snapshot limits source/message/path copies, uses bounded plain newline lookup and linear diagnostic locators, and preserves real line/error/native interruption contracts. Cross-host large-input, copied delivery, private component and typed embedding evidence are in docs/toml-diagnostics.md and progress. |
| AR4 | Notices/provenance hardening, audit A4/A5 | Verified. Complete declared source notices, unconditional provenance checks and guards for all 66 assertion-dependent gate entries passed focused and fresh full acceptance. The 75-check gate includes 221 Rust tests plus one rustdoc, 52 process/PTY suites, 16 probes and both exact provenance reconstructions. Policy and coverage are in docs/verification.md and progress. |

Before accepting each milestone run the fresh complete current gate plus new
applicable fixtures and provenance reconstruction. Keep failure/partial-effect
receipts honest. Complete a coherent slice per interval, with intervals as cadence.
Keep this existing schedule active for the selected queue. Pause after verified
AR2–AR4 completion for the next human scope decision, preserving other settings.
Optional usability/feature proposals, licensing/release/platform decisions and
deferred integration tracks require later scope.

AR2–AR4 are accepted. Pause this saved heartbeat after verified integration
and wait for a new human scope selection.

### Completed queue — task-runner onboarding, November 6, 2026

Josh requested the next few task-runner-first items, a release-oriented README,
and resumption of the saved 30-minute cadence. The T2–T4 queue below is complete.
The selected queue is **TR1 -> TR2 -> TR3**. Its initial documentation checkpoint
reworked the README around a first project/task/live value and moved the detailed
manual to docs/runtime-reference.md. TR1 is accepted. TR2-A/B's caller contract and
raw LuaUnit/Lester qualification are verified. TR2-C now qualifies Test.Builder's
supported object/output API with a reproducible two-line stream-ownership patch.
TR2-D1 now implements its ordinary Fennel check/case functions, live workspace
and real summary suite against [the recorded contract](docs/testing.md). TR2-D2
adds the ordinary checked wrapper and static test task. AR1 now records the
whole-project Claude audit and locally verified findings in
[docs/project-audit.md](docs/project-audit.md). Remaining task/live/artifact
delivery was selected pending human reprioritization. TR2-D3 added the separate
opt-in executable Fennel test project through the same ordinary wrapper. TR2-D4
completes explicit copied/compiled delivery and the fresh final acceptance gate.
TR2 is accepted. TR3-A selects the [starter contract](docs/starter.md) for a small
textstats FILE tool. TR3-B now implements the source tool, ordinary case factory
and explicit frozen fresh-copy recipe. TR3-C1 adds executable project setup and
ordinary run/check tasks. TR3-C2 adds ordinary test/run-test and a lazy test task.
TR3-C3A adds ordinary nine-operation build/run-build functions and TR3-C3B
registers the lazy build task. TR3-C4A adds ordinary scope-aware verify/run-verify.
TR3-C4B registers the lazy scope-aware verify task.
TR3-D verifies explicit copied-source and relocated ordinary-Lua delivery.
The TR1–TR3 queue completed and its cadence was paused. The November 7 audit
queue above now supplies the current selection.
Complete one coherent chunk per interval and resume partial selected work.

| Order | Increment | Purpose / first bounded action |
| --- | --- | --- |
| TR1 | Tool identity with --version | Complete November 6. Cargo-derived package version, existing early help/query output handling, literal source/task boundaries, copied release identity. Fresh 52-command gate plus provenance/copy passed with 176 Rust tests + rustdoc, 39 PTY suites and eight probes. Contract in docs/cli-identity.md. |
| TR2 | Reuse a Lua test library for Fennel tasks | Complete November 6. Project-owned Test.Builder-backed ordinary check/run functions, static TOML/executable Fennel tasks, copied Fino and complete relocated compiled Lua/engine/notices/patch delivery. Fresh 59-command gate plus two provenance checks passed with 191 Rust tests + rustdoc, 42 PTY suites and 12 probes. Contract and limits in docs/testing.md. |
| TR3 | Copyable Fennel project starter and verify workflow | Complete November 7. Copyable textstats source project with ordinary run/check/test/build/verify, explicit ROOT/current-VM scope and live values. Complete source dependencies/engine evidence and relocated three-Lua/five-notice runtime pass in Fino Lua 5.4 and ordinary Lua 5.5. Fresh 69 serial checks (67 ROADMAP commands and two provenance scripts) passed with 219 Rust tests + rustdoc, 50 PTY suites and 12 probes. Contract in docs/starter.md. |

Josh requested Claude review through kit before merges. Apply it to the current
branch and each subsequent coherent chunk. Finish and verify changes, obtain a
read-only Claude kit review, check its claims, address actionable findings and
rerun affected checks before integration. Implementation stays local/direct.

### Whole-project Claude audit — assessment complete

AR1 assessed baseline 791369e through two read-only kit/Claude Sonnet reviews,
with a full/sampled/unexamined coverage inventory and disclosed tool denials.
Local process fixtures confirmed CLI idle/drain SIGINT gaps, a plain-REPL
closed-reader panic, expensive/oversized TOML diagnostics and optimized-Python
provenance-check bypass. Source review confirmed incomplete copied-binary notice
recipes. The [audit report](docs/project-audit.md) records exact observations,
limitations, API-question dispositions, test gaps and ranked bounded responses.
No production changes or pins were modified by the assessment.

Proposed next choices are CLI signal/output reliability, bounded TOML error
construction, then notice/provenance hardening. These proposals await human scope
selection. TR2 and TR3 subsequently completed. Josh selected the confirmed
A1–A5 responses on November 7 through AR2–AR4 above. Keep Claude review before
merges. Optional proposals and deferred tracks require later selection.

**TR1 acceptance.** Select the exact standalone --version output using Cargo's
package version before coding (initial target: fino 0.1.0 plus newline, derived
from package metadata rather than another hardcoded version). Review flag/query/
source combination and option-boundary policy explicitly in a short contract.
Keep scripts/tasks receiving literal --version after their boundary. Use existing
CLI-owned stdout handling: quiet success for a closed reader; status 1 for other
write/flush failures, best-effort stderr. It must work without evaluating a VM,
Fennel config/macros, task dependencies or startup, including malformed nearby
projects. Do not add a public Lua version module, Git/dirty build metadata,
network/update probes, alias/flag redesign, or release publishing machinery.
Update help/docs and verify actual pipe/process boundaries plus the fresh gate.

**TR2 acceptance.** First define one real Fennel-module test caller and compare
existing compatible Lua libraries before implementation. LuaUnit is a candidate:
its [primary upstream README](https://github.com/bluebird75/luaunit) describes a
single-file dependency-free library and assertion use; its
[versioned documentation](https://luaunit.readthedocs.io/en/luaunit_v3_5/) describes
runner objects. The raw 3.5 pin and rejected direct-host observations are now in
docs/testing.md. Qualify required globals (especially debug), Lua version, explicit test
selection, output/capture, globals/caches, returned failures vs thrown errors,
host exit and native typed interruption before adopting. Pin exact immutable
source/license/content hashes and document maintenance/delivery tradeoffs. Reject
incompatible engines or choose a small documented adapter/process boundary;
do not expose debug/native loading, fake missing facilities, rewrite a framework
or add a dependency resolver to force a candidate through.

Use ordinary documented functions taking explicit cases/options and returning a
useful live summary/failure value, with a separate task presentation/status policy.
Keep import/list/help independent of test bodies/optional engine initialization.
Prove a genuine failing then passing Fennel test, prior effects, status and actual
interruption/recovery, scripts/direct require/tasks/REPL/embedding as applicable,
and complete relocated dependency/license delivery. Do not automatically bundle
the engine into the core: a project-owned pinned library and caller suffice.
Any new engine preparation is local/reproducible, with no global install/native
module/network resolution during task listing or normal execution. New pinned
pure-Lua preparation inside this project is authorized for this selected caller.

**TR3 acceptance.** Define the small tool's inputs, literal path/cwd bases, output,
returned live values, fail-fast semantics and optional FINO/root overrides before
coding. Use existing fino.fnl loading and ordinary modules, the qualified TR2
test function, and fino.process only where real source-check/compile commands
need a host boundary. Check explicitly listed sources with --check; it is not
recursive runtime-dependency validation and macros retain compile-time effects.
Compose check/test/build with ordinary calls, retaining original results and
stopping later work after failure. Keep the existing dev project unchanged.
No root manifest, init/template engine, graph/scheduler/retries, new context global,
path/process API or implicit dependency bundler. The README's minimal greeting
is an introduction; the starter must exercise a concrete tool/test/build workflow.

Verify a copied starter with a copied Fino executable outside the source checkout,
from another cwd and via symlinks/literal paths, with no ambient module paths.
List/help must work before optional library/tool preparation. Demonstrate success,
real failure/skip/prior effects, native interruption, direct ordinary calls and
live -i/help/source/completion/inspection. Explicitly stage all compiled tool
modules/dependencies/notices; --compile alone remains a Lua emitter. Preserve
script/task argument boundaries and normal caller-relative data I/O. Full gate
and new applicable suites precede each milestone acceptance; avoid recursive
own-project gates in task fixtures. Split each milestone into bounded chunks.

**Release preparation boundary.** The README now serves new users: source build,
first task, live development, actual library support and documentation index.
Detailed behavior is retained in docs/runtime-reference.md with incoming links
updated. Current evidence is macOS arm64/Unix; source builds, no published package
or cross-platform/static-linking claim. No project license is present; Josh must
select one before publication. Do not choose a project license, create release
artifacts/tags/CI publishing, change repository visibility/location, push releases
or install globally under this queue. Existing third-party notices stay intact.
A release-oriented README is not release authorization. Runtime identity/testing/
starter work are local product preparation, not the whole P5 phase.

Re-enable the existing 30-minute heartbeat for TR1–TR3, keeping its name/thread/
notification preferences. Keep branch -> work/verify -> commit -> merge -> push.
After verified TR3, pause with saved settings retained and ask for new scope;
do not begin broader P1–P5 or D1–D4 by default. Publication/license/platform
choices remain separate human decisions and do not block these local increments.

### Completed queue — everyday project tasks, November 6, 2026

Josh selected the next few priorities after TOML, reaffirming task runner first
and re-enabling the existing 30-minute cadence. The next daily-use workload is
Fino's own development. The initial review found only check under dev/;
T2 now provides check/build/test, and T4 composes them as verify-rust. Reuse that
verified process/result model and the existing executable project format before
adding new runner mechanisms or unrelated libraries.

| Order | Increment | First bounded slice / resulting use |
| --- | --- | --- |
| T2 | Own-project build and test tasks | Complete November 6: ordinary build/test functions and static wrappers, native/live results and own-checkout invocations. Its fresh 47-command gate plus provenance/own test passed: 167 Rust tests + rustdoc, 35 PTY suites, seven probes. |
| T3 | Convenient opt-in Fennel task defaults | Complete November 6: dev/fennel/fino.fnl lazily delegates check/test/build with captured cargo/checkout defaults and zero/one/two literal override args. Original dev APIs/manifest unchanged. Fresh 49-command gate plus provenance/other-cwd own check passed: 172 Rust tests + rustdoc, 36 PTY suites, eight probes. T4 work is tracked below. |
| T4 | Serial verify-rust workflow | Complete November 6: ordinary serial functions plus static/default tasks, original workspaces/native statuses and stop-on-failure. Fresh 51-command gate plus provenance/other-cwd own workflow passed: 176 Rust tests + rustdoc, 38 PTY suites, eight probes. Real Cargo test failure 101 retained check data/skipped build; corrected test completed all four commands. |

The selected T2–T4 queue is verified complete. Its completion pause is superseded
by the TR1–TR3 selection above. Do not replay this implementation or gate; broader
roadmap and deferred tracks are not newly authorized by queue completion.

**T2 acceptance.** Export documented ordinary build/test functions and thin task
wrappers; preserve check/run's current behavior. Select exact argv before coding:
build uses CARGO build --offline --locked --all-targets, test uses CARGO test
--offline --locked, both with child cwd ROOT, inherited stdout/stderr and EOF
stdin via fino.process. Validate exact nonempty UTF-8/no-NUL CARGO ROOT before
effects; no arbitrary forwarded flags, shell strings, tool probes or implicit cwd
changes. Reuse the T1 returned-status/failure/typed interruption policy, retaining
the actual process result/failure and earlier effects. Import/help/listing must
work without initializing the process module or finding Cargo. Verify literal
argv/other-cwd invocation, real tiny Cargo fixtures, failure and native cancellation,
-i/public embedding/help/source/identity, and explicit compiled host dependency.
Do not execute this project's own build/test/gate recursively inside task tests;
full gate and any actual own-project invocation run separately at top level.

**T3 acceptance.** Settle config-root capture and optional argument policy in a
bounded design/source check first. Existing Fennel loading executes the selected
resolved manifest with ordinary file arg[0] and restores arg afterward; verify
that context with other-cwd and symlink fixtures before relying on it. Capture
root/tool defaults as ordinary closure values, lazily require dev functions only
inside task bodies, and allow explicit literal overrides with documented arity.
Keep runtime data cwd unchanged. No new context global, path library, root-file
discovery/default, parser or CLI syntax unless evidence requires a separate
material design decision. Put the facade below dev/fennel so dev/fino.toml remains
unambiguous and root/example/test discovery is unchanged. Fennel config setup is
executable; queries never dispatch bodies, load optional tools or probe executables.
Verify defaults/overrides/help and actual live return/closure identities.

**T4 acceptance.** Define deterministic check -> test -> build order and a small
aggregate of the original returned workspaces, with success/completed/failed and
an inert describe helper as useful. Use normal function calls/control flow; no
manifest dependencies, graph engine, scheduler, retries, parallel execution or
generic command-plan API. Stop after the first failure, retain earlier native
statuses/results/effects, and propagate typed interruption instead of normalizing
it. Callable through require, scripts, both task forms and the REPL. Verify order,
skipped work, alias identity, statuses, clean output ownership, other-cwd use,
live inspection and cancellation. Never launch the full PTY/gate suite from this
function or its own acceptance fixtures; name/help must say Rust verification.

One coherent chunk per interval; resume partial work before advancing T2 -> T3
-> T4. Milestones may span runs. Before acceptance run the full current ROADMAP
gate plus relevant new process/PTY suites. Prefer standard Lua tables/functions
and existing fino.process/project/metadata APIs; no new package is needed for
these explicit calls. If a real missing utility emerges, inspect standard Lua
and compatible upstream packages before proposing an adapter or host primitive.
No extra data formats, file utilities, shell completion/flag redesign, package
resolver, release/platform work or D1–D4 track is selected by this queue. At T4
completion stop for the next human scope decision with saved cadence retained.

### Completed general TOML queue — accepted November 6, 2026

Josh selected reusable TOML data support and re-enabled the existing 30-minute
cadence after FL1. The [TL1 contract/qualification](docs/toml.md) is current.
Tasks remain ordinary functions; use a Lua library with explicit data/error
policies. The static Rust TOML project reader and fino.fnl loader remain independent
and unchanged. TL1 is accepted after the fresh full gate; the later T2–T4
selection above supersedes its completed-queue wait.

| Chunk | Work | State / next bounded action |
| --- | --- | --- |
| TL1-A | Compare/pin upstream and reproduce raw behavior | Complete: immutable Tinytoml pin/notices and both-host raw hazard evidence; original raw engine remains unexposed unchanged. |
| TL1-B | Prove a bounded compatibility patch or reselect | Complete: all nine reproduced raw hazards addressed by a reproducible derived snapshot; original source retained. Cross-host numeric/kind/key/size proof, no parser rewrite. |
| TL1-C | Public ordinary module/lazy loader and real consumer | Complete: public portable module/lazy actual-function help; ordinary file workspace with script and both task forms, inert queries, other-cwd/live embedding/error checks. |
| TL1-D | Delivery/interaction/full-gate acceptance | Complete November 6: copied Fino and relocated compiled consumers in both Lua hosts, complete license/provenance/patch tree, two real in-codec Ctrl-C recoveries. Fresh 45-command gate plus reconstruction passed: 161 Rust tests + rustdoc, 33 PTY suites, seven probes and strict checks. TL1 accepted. |

The selected TL1 queue is complete. Its completion pause was superseded by the
T2–T4 task-workflow selection above; do not replay TOML work. No other unselected
implementation or deferred D1–D4 work is authorized. Preserve the original raw hazard probe and
exact upstream/derived patch provenance as regression evidence. The public value
codec makes no full upstream conformance, comment/order preservation, arbitrary-
precision, other-platform/ABI or asynchronous native-I/O cancellation promise.

### Completed Fennel project queue — November 6, 2026

The user selected **FL1 — fino.fnl project loading** next and requested that the
scheduled work follow it. FL1 is accepted November 6 after its fresh full gate;
stop this completed selected queue and wait for a new human scope decision. The [contract](docs/fennel-project-loading.md) is the durable
implementation target; do not repeat the completed November 5 assessment/probe.

| Chunk | Selected work | Checkpoint / next action |
| --- | --- | --- |
| FL1-A | Settle project schema, effect timing, discovery, paths and runtime ownership | Contract/source review complete November 6; documentation-only, no loader behavior claimed. |
| FL1-B | File selection and explicit runtime-owned Fennel loading/direct-function invocation | Implemented November 6; explicit ProjectFile/FennelProject embedding APIs and focused validation/closure/argv/root/typed-cancellation fixtures. Fresh full gate: 148 Rust tests plus one rustdoc example, 30 PTY suites, two probes and strict Rust checks; CLI unchanged. |
| FL1-C | CLI queries/tasks/explicit project modes, separate Fennel example and executable docs | Implemented November 6. Fennel queries execute setup once without task dispatch; TOML queries stay static; protected dispatch/live -i, separate lazy dev example/public host, real output/status/Ctrl-C fixtures. Fresh full gate passed: 148 Rust tests plus one rustdoc example, 31 PTY suites, two probes and strict Rust checks. |
| FL1-D | Complete acceptance | Complete November 6: all 38 current gate commands passed, including the new Fennel project CLI/public-host/process suite. FL1 accepted; stop for a new scope selection. |

FL1 acceptance requires:

- Tasks are ordinary documented function values in plain descriptors, not a new
  task language. List/help validate metadata without calling task bodies or
  probing tools. Fennel config top-level/macros may execute for these queries;
  disclose that distinction. TOML queries retain their no-VM/static guarantee.
- Nearest discovery recognizes both names; same-directory coexistence requires
  explicit file selection before evaluation. Invalid nearest files do not fall
  back. Preserve literal roots, caller cwd/data paths, deferred optional imports,
  cache precedence and opt-in project behavior for scripts/REPL.
- Keep static Project load/discovery separate from VM evaluation; retain actual
  functions/config values in the owning Runtime, snapshot validated metadata,
  load once per CLI call and use protected invocation/typed cancellation. Preserve
  task argv/return arity/live identities and existing error/output/status rules.
- Do not evaluate a Fennel project for --project + --check/--compile: reject that
  combination before effects. Ordinary --check/--compile fino.fnl remain source
  operations with existing explicit compile-time macro semantics.
- Prove these with focused Rust and real PTY/process fixtures, including config
  effects once, zero task-body calls for queries, missing optional dependencies,
  errors/interruption cleanup, live -i/embedding help/inspection and source paths.
  Run the full gate before milestone acceptance. Partial verified slices may
  merge while FL1 remains incomplete; keep actual evidence in progress.md.

Do not begin a general TOML API, task graph, package resolver, reload framework,
release/platform work or deferred D1–D4 as part of FL1.

### Completed execution queue — November 5, 2026

The user selected task-runner-first development and Lua ecosystem reuse. The
existing task discovery, serial composition, process library and CLI parser are
the foundation. T1 and C1/C2/C3 are accepted; the selected queue is complete. The project-automation
increment preceded the reusable JSON support sequence below.
Do not repeat completed work or start unrelated capabilities.

| Order | Increment | State / concrete caller |
| --- | --- | --- |
| T1 | Use Fino for its own project automation | Complete November 5: [development check task](docs/development-tasks.md) under dev/, ordinary check/run functions, inherited output and live results. Own-project check plus fresh full gate passed: 132 Rust tests, 28 PTY suites, parser probe and strict Rust checks. |
| C2 | Reuse a pinned pure-Lua JSON library | Complete November 5: [Lunajson/JSON boundary](docs/json.md), unchanged pin, lazy fino.json, explicit null, native mutable tables, limits and error policy; scripts/tasks/REPL/embedding and relocated ordinary Lua verified. Fresh full gate: 137 Rust tests, 29 PTY suites, two probes and strict Rust checks. |
| C3 | JSON reporting through ordinary functions | Complete November 5: [whole-report JSON](docs/report-json.md), ordered rows/totals snapshots, lazy formatting, checked data write/flush, unchanged text default and positional APIs. Fresh full gate: 140 Rust tests, 30 PTY suites, two probes and strict Rust checks; copied/source-free ordinary-Lua delivery verified. |

**T1 acceptance — a real task workflow before another standalone feature.**

- Use this project's own build/check commands as the first caller. Inspect the
  existing verification gate and select a small useful slice first; do not wrap
  every command at once. Define task inputs, cwd/path bases, output ownership,
  returned status/results, failure propagation and cancellation before coding.
- Choose manifest/module placement explicitly. Preserve existing nearest-project
  discovery, opt-in script behavior and fixture isolation; do not silently change
  unrelated tasks or add a root manifest without assessing discovery effects.
- Export ordinary functions that also work through require and at the REPL.
  Compose with explicit calls and live return values. Keep listing/help static
  and independent of tool availability, task bodies and optional dependencies.
- Reuse the existing fino.process argv/cwd/env/output/cancellation contract and
  data-only task metadata. Preserve actual command statuses, stop subsequent work
  after failure and retain completed steps/effects for inspection. No shell DSL,
  automatic retries, scheduler, parallel graph engine or new process API.
- Compare existing standard Lua facilities/packages before adding a utility.
  Record concrete missing behavior and why a thin adapter or host binding is
  necessary if reuse is insufficient; do not add a dependency just to fill a slot.
- Verify execution from another cwd, exact arguments, live -i/embedding inspection,
  inert help and failure/cancellation using focused local fixtures. Use the full
  gate before acceptance. Keep acceptance checks outside the task under test so
  a task wrapping verification cannot recursively launch its own acceptance gate.
- Document the everyday invocation and remaining friction. Native/event-loop,
  provider/editor work, automatic dependency resolution and global installation
  remain deferred or unselected. This increment adds project-owned tools, not a
  new automation engine to the runtime.

The first scheduled chunk defined T1's [bounded contract](docs/development-tasks.md):
one check task, two existing commands, explicit CARGO/ROOT, a dev-local manifest
and the current process boundary. The first slice is accepted after its fresh
gate and actual own-project invocation. C2 and C3 are also accepted. Do not expand
the task workflow or wrap the full gate as a task. Resume partial selected work first. After
T1, C2 and C3, the cadence stopped for the next scope decision. FL1 above is the
subsequent explicit selection; broader P1–P5 remain capability areas.

### Completed foundation order — October 22

Updated October 22 after the Fino naming decision and Finocchio review. P1–P5
are capability areas, not five large serial implementation blocks. Pull a small
part of distribution polish forward and qualify an existing portable library
before designing project configuration.

| Order | Bounded increment | Result / exit criterion |
| --- | --- | --- |
| 1 (complete) | Finish the Fino rename | Completed October 22: package/library/binary, help, shebangs, embedding examples, Rust/PTY fixtures and active docs use Fino/`fino`; full gate passed (101 Rust tests and 15 PTY suites). Checkout, startup/history paths and historical evidence retained. |
| 2 (complete) | P1 multi-file reporting tool | Completed October 22: report.summary reusable module, thin summarize entry, ordered rows/totals, live documented helpers, other-cwd/PATH and source-free compiled relocation. Full gate passed with 101 Rust tests and 16 PTY suites; [walkthrough](docs/reporting.md). P1's broader consumer work remains open. |
| 3 (complete: first library and consumer) | First P2 toolbox library | [Capture contract](docs/process.md): ordinary fino.process module, literal argv, child cwd/env, bounded byte I/O, status/failure and interruption/cleanup. [Real compiler consumer](docs/build-task.md) verified with actual schema inputs, ordered artifacts, retained results, fail-fast behavior, embedding and emitted-module relocation. Full gate October 22: 109 Rust tests and 21 PTY suites. Broader P2 remains open. |
| 4 (complete) | Finocchio compatibility slice (P2/P4) | Completed October 22: pinned unchanged export, explicit preparation/provenance, source/Lua/relocation, exact arity/errors/effects/limits, optional help/schema inspection/report text. Full gate passed: 101 Rust tests and 17 PTY suites. Keep it optional; [evidence](docs/schema-compatibility.md). |
| 5 (complete) | P3 project/tasks discovery and first invocation | Completed October 22 under direct user instruction: data-only fino.toml, nearest/explicit selection, literal project/macro roots, static listing/help before VM creation, ordinary exported-function invocation and -i. Full gate: 103 Rust tests and 18 PTY suites. [Contract](docs/projects.md). |
| 6 (complete) | Serial composition proof with ordinary functions | Completed October 22: compare task calls reporting twice, retains both returned tables and computes delta snapshots. Inert help, fail-fast/prior output, live reuse and source-free compiled execution verified. Full gate: 103 Rust tests and 19 PTY suites. No graph runner justified. |
| 7 (complete) | P5 local onboarding/distribution walkthrough | [Quickstart](docs/quickstart.md) and executable documentation/PTY fixture verify a copied release plus explicit application files outside the checkout: first script/live values, report/project/task, optional prepared Lua dependency, compilation, relocation and failures. Fresh offline release build and full gate passed October 22: 109 Rust tests, 22 PTY suites. Size/startup/system-library observations recorded; no global installation, publishing or release. |
| 8 (complete; direct user selection) | Help metadata for file-script functions | Executed Fennel file/inline/stdin chunks retain argument lists/docstrings on actual functions, aliases, returned closures and macro-generated functions, through -i/embedding. Uses the pinned compiler's metadata option; emitted Lua stays independent. Fresh release and full gate passed October 22: 113 Rust tests, 23 PTY suites. Schedule active every 30 minutes per the user's request. |

The initial six-item queue completed October 22 with the compiler consumer. The
user then resumed the cadence with the P5 local onboarding/distribution scope
(row 7), which is now complete and verified. The cadence was paused at that
completion boundary; its saved settings remained available. The user subsequently
selected file-script help metadata (row 8), now verified, and explicitly re-enabled
scheduling. The subsequent read-only review is complete and the user approved
its three ranked next choices below. That bounded queue is now complete and the
cadence was paused with its settings retained. On October 23 the user requested
the next few items and resumed scheduling; the selected queue below is now active.
P1/P2/P4/P5 remain broader planned areas, not permission to invent another
library or begin deferred tracks.

The first toolbox and schema experiment may exchange order if the report is
already useful with standard Lua I/O; do not invent a library just to fill a slot.
The first report established that case; schema qualification is now complete.
Pure-Lua compatibility work can precede task configuration; native/event-loop
support remains a separate deferred decision. Broader distribution work follows
once there is a useful tool/library/project workflow to distribute.

Keep the rename behavior-preserving. New aliases, result-printing controls,
explicit REPL selection and piped-input defaults get their own CLI increment
after the report exposes the desired workflow. No requirement to settle the
entire CLI before using Fino; no speculative renames just to imitate Babashka.

The old R/S acceptance criteria preserve behavior except where a later deliberate
CLI decision explicitly replaces it. Do not reset numbering, scope or live values
as a side effect of naming/presentation changes. Agents, native/event-loop work,
connected editors and an interactive Lua frontend stay deferred.

| Priority | Milestone | State / dependency |
| --- | --- | --- |
| P1 | Daily use on real tools | Reporting and local compiler consumers verified; broader daily-use/performance/friction evidence remains |
| P2 | A small, dependable scripting toolbox | First argv capture library and real compiler consumer verified; broader toolbox remains planned |
| P3 | Project conventions and tasks in ordinary code | Discovery, both config formats, explicit paths, inert task bodies and ordinary composition complete; T1 check exists and T2–T4 extend everyday task use |
| P4 | Reproducible access to more Lua libraries | First portable Finocchio qualification complete; broader dependency work planned and native/loop work still deferred |
| P5 | A distributable daily development environment | Rename and local onboarding/isolated staging slice verified; broader platforms/release/update policy remain planned |

### Next choices — October 22 roadmap review

The selected script-function metadata increment and its subsequent read-only
roadmap review are complete. The user subsequently approved this list; work
through the three items in order, one bounded chunk per interval. All three are
now verified complete; the saved 30-minute cadence is paused at this boundary.
The original review changed no runtime code; each implementation needs its own
fresh verification. Do not expand this queue into the broader P1–P5 phases.

1. **Handle CLI-owned stdout failures predictably.** Complete October 22.
   A local probe with no pipe readers makes `fino --help` panic with status 101.
   The same source pattern (`println!`) is used for static task listing/help;
   those paths were reviewed, not separately reproduced. Use fallible writes
   for these CLI-owned surfaces, choose/document the broken-pipe exit contract,
   and verify ordinary output, immediate closure and early downstream exit with
   real process fixtures. Keep static listing/help free of VM/task execution.
   Explicitly separate native Lua I/O: the same probe saw `print` and unchecked
   `io.write` finish 0, while checked `io.write`/flush produced a runtime error
   and status 1. Do not promise automatic detection of ignored Lua I/O errors
   or change embedding-host stdio globally. Review compiler, pager and background
   output boundaries for regression coverage without replacing their contracts.
   Selected contract: informational `--help`/`--tasks`/`--task-help` quietly stop
   with status 0 on EPIPE; other write failures exit 1. Error diagnostics are
   best effort when stderr is closed. Native Lua and compiler/pager/background
   output keep their separate contracts. Fresh full gate passed: 113 Rust tests,
   strict Clippy/format/build/rustdoc and all 24 PTY/process suites, including
   immediate/early pipe closure, non-pipe write failures and a closed stderr.
2. **Design, then add foreground child output without capture.** Complete October
   22. The [per-stream contract](docs/process-output.md) preceded implementation:
   stdout/stderr independently select capture (default) or inherit. Inherited
   bytes go directly to host OS descriptors, are nil in normal/partial results,
   and do not consume the capture budget. Status, supplied-byte/EOF stdin,
   interruption and owned-child cleanup remain intact. Incremental binary output,
   mixed modes, blocked inherited output/input, CLI and embedding cancellation,
   REPL recovery and retained results passed. Fresh full gate: 115 Rust tests,
   strict Clippy/format/build/rustdoc and all 25 PTY/process suites. The compiler
   consumer still captures by default. No interactive stdin, async handle,
   scheduler, pipeline builder or native event loop was added.
3. **Add one filesystem preparation primitive with a real caller.** Complete
   October 22. The quickstart
   uses shell directory creation and schema preparation uses Python mkdir/copy/hash
   and JSON receipts. Start with explicit directory creation needed by compiler
   artifact parents, deciding existing-file/directory, symlink, permissions and
   native-error behavior. Exercise it as an ordinary library from a small local
   preparation function, scripts, REPL and embedding. Do not rewrite the pinned
   dependency preparer, add recursive traversal/copy/hash/JSON as one increment,
   or turn directory creation into an implicit compiler side effect.
   [Directory contract](docs/filesystem.md), native fino.fs.mkdir and ordinary
   prepare.directories/task are implemented. Strict/default and recursive/idempotent
   modes, native symlinks/errors/umask, validation before effects, retained batch
   failures, actual compiler preparation, metadata/identity, embedding and relocated
   Lua passed. Fresh full gate: 118 Rust tests, strict Clippy/format/build/rustdoc
   and all 26 PTY/process suites, including rebuilt release onboarding.

These choices fit P1/P2 and preserve the completed P3/P4/onboarding work. CLI
aliases/stream modes, additional pure-Lua packages and supported-platform policy
remain later choices; none requires reopening D1–D4. The pipeline observation
uses the existing debug executable and is not a fresh-build acceptance gate.
Exact outputs: [closed-pipe review evidence](target/fino-roadmap-review-20261022T213218/closed-pipe-observations.json).

### Retained support sequence — October 23: command-line data tools

The user asked to pick the next few roadmap items and re-enable scheduling.
Select the following bounded sequence, with one coherent chunk per 30-minute
interval. Each milestone may span intervals; resume partial work first. This
selection authorizes the contracts, focused library/package qualification,
implementation, examples and verification described here. It does not admit
the rest of P1–P5 automatically. C1 is complete. The November 5 current execution
queue puts T1 ahead of C2/C3; the acceptance criteria here remain in force.

| Order | Increment | State / concrete caller |
| --- | --- | --- |
| C1 | Reusable script argument parsing and generated help | Complete October 23: [adapter and report integration](docs/cli.md), inert help/errors, literal filename boundaries, live values and complete ordinary-Lua delivery verified. Fresh full gate passed: 127 Rust tests, 27 PTY suites, parser probe and strict Rust checks. |
| C2 | A pinned pure-Lua JSON library and documented data boundary | Complete November 5; see the current queue and [JSON contract](docs/json.md). |
| C3 | Machine-readable reporting through the same live workspace | Complete November 5; see the current queue and [report JSON contract](docs/report-json.md). |

**Why this order:** at selection, the report entry treated every argument as a filename,
including --help; C1 supplied explicit help/options. It printed only a human
text format, and its live workspace contained functions, so blindly serializing
it was not an interchange format. There was no selected runtime JSON library;
schema preparation's Python JSON receipts did not establish one. These were
source/documentation gaps that motivated C2/C3. The sequence gives both small
libraries a real consumer and exercises P1/P2/P4 with ordinary modules.

**C1 acceptance — ordinary argv parsing, inert help.**

- Compare a compatible existing pure-Lua parser with a focused Lua/Fennel module;
  record the maintenance/size/behavior decision before implementation. Keep the
  selected API usable through ordinary require in scripts, REPL and embedding;
  it must not terminate the host or print automatically on parse failure.
- Start with booleans, string-valued options and positional operands needed by
  the reporting caller. Decide aliases, duplicates, unknown options, missing
  values and -- handling explicitly; do not add a subcommand or coercion DSL.
  Help rendering returns text from declarations without file reads, process
  execution, task bodies or optional JSON initialization.
- Integrate report help first, preserving ordinary positional/default text
  behavior and summary.report's library API. Explicitly document/test the new
  --help versus literal-filename rule, using -- for option-shaped filenames.
  Interpreter option boundaries and positional task APIs remain separate.
- Verify errors before input effects, no-argument/help behavior, spaces/Unicode,
  exact argv boundaries and in-memory help/completion/inspection. Retain plain-Lua
  portability of the reporting consumer with an explicit complete dependency
  tree if a new module is introduced. Do not claim --compile bundles modules.

**C2 acceptance — reusable data support through Lua's ecosystem.**

- Compare a small number of pure-Lua JSON implementations using primary upstream
  sources; select/pin one compatible with this Lua 5.4 host. Retain source,
  revision/content checks and license notices. Choose/document bundled versus
  project-local delivery and any thin adapter; do not write another JSON parser,
  use C/native modules or create a registry/package manager.
- Define JSON null versus absent/nil, empty array versus object, strings/UTF-8,
  numbers/precision limits, malformed/trailing input, cycles, unsupported values
  and error returns before exposing the API. Test/disclose limits instead of
  promising exact arbitrary integers, lossless round trips or a sandbox.
- Make encoder/decoder ordinary callable values with help where practical;
  inspection must not parse/encode or invoke user callbacks. Preserve existing
  Lua/Fennel values and optional schema behavior; JSON is an explicit boundary.
- Qualify scripts, REPL, embedding and relocated ordinary-Lua use with complete
  source/license contents. Runtime require support is not a claim about the
  separate compile-time macro loader. No network/global installation is needed
  for the resulting local fixtures; upstream research/pinned vendoring is allowed.

**C3 acceptance — a real composable report command.**

- Add explicit --format json using C1/C2, retaining current text output by
  default. Keep counting, task composition and the mutable live workspace useful;
  serialization selects plain rows/totals with a documented shape, excluding
  helper functions and host handles. Define snapshot versus current-value
  behavior explicitly and keep formatting reusable without printing.
- Read/validate all inputs and serialize successfully before writing the report.
  Failures before output leave stdout empty; detected write/flush failures use a
  clear nonzero status, with partial external effects honestly retained. Test
  exact JSON stdout, clean stderr, duplicate/order behavior, escaped filenames,
  unreadable input and real closed/early downstream pipes. Do not extend static
  CLI quiet-EPIPE success to artifacts or data output implicitly.
- Verify invocation from another cwd/PATH, inert library imports and help, -i
  identity/help/source/inspection, embedding, and check/compile/relocation with
  all pure-Lua dependencies and notices. Update executable docs/onboarding as
  needed. Use fixtures and a real JSON reader; no live services/providers.
- This selects whole-report JSON, not JSONL/record streaming, automatic result
  printing, generic stream flags or a new piped-input default.

For each accepted implementation milestone, run the complete gate below plus
new applicable suites and update the durable progress checkpoint. The previous
118 Rust tests/26 PTY suites are inherited evidence until rerun for new changes.
The completed C1 pins its parser and adapter contract in docs/cli.md;
C2's selected package/API is documented in docs/json.md. D1–D4,
further filesystem/process features, shell completion and release/platform work
remain outside this queue except the explicitly selected T1 workflow above.
After the current T1/C2/C3 queue, stop for a new scope decision.

### P1 — Daily use on real tools

Use Fino for real project automation, one bounded increment at a time. The
accepted T1/T2–T4 workflows automate Fino's own development; TR1–TR3 above
now target identity, Lua-backed tests and a copyable Fennel project. Reporting
and data tools supply reusable task helpers. Prefer an actual project need over another
syntax demo. Develop functions interactively, then save them as ordinary modules
and expose useful entry points through static task metadata.

Acceptance:

- Each tool has a stated purpose, small realistic fixtures, documented invocation,
  useful failures/statuses and stdout that composes with a shell pipeline.
- Use the bb-playground crosswalk to select self-checking workflows, prioritizing
  task discovery, build/check execution, ordinary function composition and useful
  failure inspection. Add data transformations when those workflows need them.
- Develop through the REPL, save ordinary Fennel/Lua modules, run as a script,
  inspect its returns with `-i`, and check/compile/run a Lua artifact where useful.
  Verify help/completion/inspection with the actual returned data or handles.
- Exercise invocation outside the project cwd and the documented module-root,
  argument, startup and output rules. Preserve explicit initialization semantics.
- Record friction with a reproduction and classify the remedy: documentation,
  runner behavior, a reusable library or an optional integration. Avoid ad hoc
  shell strings/global installations to disguise a missing host capability.
- Capture representative startup/usage observations, distinguishing measured
  results from expectations. No performance target is asserted yet.
- Record CLI friction without treating existing names/defaults as fixed. Use
  the CLI review above when choosing any intentional changes.

First P1 slice completed October 22: `examples/summarize.fnl` now uses the ordinary
`report.summary` module, accepts multiple files and returns rows/totals plus
documented describe/format/refresh functions. Existing single-file output and
embedding behavior remain compatible. [The walkthrough](docs/reporting.md) records
the source/REPL/compiled workflow, fixtures and limits. Manual dependency-tree
compilation is packaging friction; standard Lua I/O was adequate for this tool.
The optional schema library is now qualified, and initial project/task discovery
and ordinary-function composition work. A local compiler consumer now exercises
the process contract and passed the full gate (109 Rust tests, 21 PTY suites).
Further data/directory libraries need
their own friction evidence.
P1 is not complete merely because its
first reporting slice passed.

### P2 — A small, dependable scripting toolbox

Prioritize filesystem/path operations, subprocesses, CLI parsing and JSON/data
conversion based on P1. HTTP and other facilities follow demonstrated needs.
Prefer standard Lua facilities and existing Lua packages per capability; compare
maintenance/compatibility, licenses, delivery and ownership requirements before
choosing an adapter or focused Rust binding for a demonstrated host gap.
Library/module names and bundled dependencies are still design decisions.

Design checkpoint completed October 22: [process contract](docs/process.md),
grounded in examples/schema/prepare.py and local check subprocess calls. Selected
a focused Rust host binding with literal argv, child cwd/env, bounded byte capture,
status/spawn-error distinction and cooperative interruption with explicit cleanup.
The capture surface is implemented with focused library/process/PTY fixtures;
the full gate passed October 22 (109 Rust tests and 20 PTY suites). The separate
[compiler consumer](docs/build-task.md) passed its full gate (109 Rust tests and
21 PTY suites). The first selected library/real-consumer increment is complete;
explicit inherited stdout/stderr subsequently passed its full gate (115 Rust
tests and 25 PTY/process suites). Inherited stdin/interactive children and broader
process facilities remain later increments. This is a general host capability, not permission to
reopen Lua native-module/event-loop integration or spawn live agent providers.
The separate explicit directory-creation slice and its preparation task also
passed the full gate (118 Rust tests, 26 PTY/process suites). Filesystem traversal,
copying and broader toolbox facilities remain unselected; this does not mark P2
complete or port the existing dependency preparer.

Acceptance:

- The first selected library removes observed friction in a real P1 tool and is
  usable from scripts, the REPL and an embedding host through ordinary require.
- Filesystem operations retain useful native errors and predictable path/byte
  behavior. Process helpers use argv by default, with explicit shell execution,
  clear stdin/capture/inherit modes, cwd/env, exit status, cancellation and cleanup.
- Data/CLI helpers have clear error and encoding contracts. Expose help/signatures
  where possible and metadata for described Rust handles, without requiring every
  third-party Lua module to adopt a custom object system.
- Use fixtures/local processes for checks. Do not add provider/network dependencies
  or silently install/download packages to make the initial toolbox work.
- Evaluate Finocchio's portable schemas/contracts as an optional existing library;
  prove host diagnostics, inspection and packaging compatibility before adopting.

### P3 — Project conventions and tasks in ordinary code

Add a predictable way to describe a project's module paths, development helpers
and named tasks, informed by Babashka's project/task experience. Keep tasks as
ordinary functions/modules with a small discovery layer, not a second shell DSL.
Choose manifest filename/format and task-command syntax after P1; do not assume
that a Fennel-looking config must be evaluated automatically.

First slice completed October 22: data-only `fino.toml` version 1; opt-in
`--project`, nearest-ancestor discovery for task commands, `--tasks`,
`--task-help NAME`, `--task NAME` and -i handoff. Task metadata remains static;
modules/exports are ordinary Lua/Fennel values loaded only on explicit execution.
See [the implemented contract](docs/projects.md) for path/cwd/cache/argument rules.
The initial P3 milestone completed after the October 22 serial-composition proof:
the compare task uses explicit ordinary calls and local live results as its small
serial dependency model. Failures stop later work without rolling back earlier
output. Public functions remain directly reusable; no manifest dependency graph
was justified by this example. Further scheduling/hooks/completion enhancements
remain separate future work rather than mandatory expansion of the first milestone.

The November 5 T1 increment moves everyday project automation ahead of further
standalone data features. It exercises the existing P3 surface with real build/
check functions; additional core task mechanisms require separate evidence.

Acceptance:

- Specify project discovery and explicit overrides, relative path bases, runtime
  versus macro paths, precedence, caches and script-root/cwd interactions.
- Separate data/config discovery from executable startup/task bodies. `--check`
  and `--compile` must not unexpectedly execute project automation; Fennel's
  existing compile-time macro behavior remains explicit.
- List named tasks with help, pass arguments unambiguously, report task failures,
  and support a small explicit serial dependency model. Task functions should
  also be callable and inspectable in the REPL. Parallel scheduling comes later.
- Keep task docs/listing independent of optional dependency initialization; specify
  task/file/subcommand precedence, direct function invocation and metadata reuse.
- Start with local module trees/prepared dependencies. Do not implicitly build a
  registry/package manager; decide reproducibility/version recording from real
  needs and available Lua tooling before adding network resolution.

### P4 — Reproducible access to more Lua libraries

Make ecosystem access operational: publish a tested compatibility matrix and
recipes for pure-Lua packages, then select a reproducible dependency convention.
Distinguish bundled core libraries, project-local modules and externally prepared
dependencies. Investigate reuse of Lua tooling before designing a new resolver.

Acceptance for each approved increment:

- Verify representative packages against the selected Lua version and exposed
  host capabilities; record versions, loading paths, licenses and limitations.
- A clean local fixture can reproduce a project's prepared dependency tree without
  mutating a global installation or relying on an unexplained developer path.
- Native modules, if D2 is explicitly reopened, have matching ABI/platform builds
  and a loader/distribution policy. Async modules additionally have one evaluator
  owner, documented loop progression while waiting for input, callback boundaries,
  cancellation and teardown. Test actual terminal/process behavior.
- Retest optional agent wrappers against their then-current APIs only after the
  runtime boundary exists. Keep live-provider calls and wrapper checkout edits
  outside this roadmap's implementation scope unless separately authorized.

### P5 — A distributable daily development environment

The Fino product / `fino` package/library/command rename completed on October 22
as a bounded increment above. Next settle a supported-platform policy. Make local
build/install/update and project onboarding predictable. A repository move,
publication, release or global installation needs its own explicit instruction.

Acceptance for approved local preparation:

- A fresh checkout/build and isolated local installation can run a useful P1 tool,
  open its workspace and load documented libraries without developer-only paths.
- Record startup/footprint and actual platform evidence. Broaden beyond macOS with
  platform checks/CI when a repository and supported targets are selected; address
  Unix-only compiler output isolation and signal/process behavior explicitly.
- Provide a short end-to-end guide covering first script, returned workspace,
  project task, a library dependency, checking and compiling. Clearly separate
  implemented features from optional/deferred capabilities.
- Maintain a progressive, self-checking capability tour inspired by bb-playground:
  verify documented commands/files, standalone/module usage and actual artifact
  contents. Do not infer packaging completeness from a successful compile alone.

The October 22 onboarding slice adds the [quickstart](docs/quickstart.md) and
`tests/onboarding_pty.py`. The test executes its marked staging/command blocks
with a copied release executable, excludes ambient module paths/personal startup,
checks actual live metadata and retained values, verifies prepared dependency
receipts and runs generated tools after moving the staged tree/removing report
sources. A fresh offline release build and full gate passed October 22 (109 Rust
tests, 22 PTY suites). Size and seven successive tiny-script timings are observations for
this host, not performance targets or cross-platform/static-linking evidence.

### Scope carried forward

Agent APIs, connected editors and an interactive Lua frontend stay optional tracks;
the Babashka framing does not reopen D1–D4 implementations. In particular, runtime
library interoperability and an interactive Lua frontend are separate decisions.
General-purpose Fennel tooling is the immediate priority. Fino/fino naming is
selected; configuration schema, exact toolbox dependencies and native-module strategy remain open decisions
to resolve through the milestones above, not capabilities claimed today.

## Working baseline

- Fennel REPL and Lua/Fennel script execution in the same mlua runtime.
- Editing, multiline input, paste, colors, history, reverse search, live completion.
- User/project startup files, ordinary extensions, help, inspection, result history.
- Described Rust userdata with field/method completion, help, and live snapshots.
- Cooperative execution interruption and bounded background output routing.
- Structured parse/compile/runtime diagnostics with excerpts, carets, macro causes,
  and filtered stacks pointing to recent earlier definitions and startup files.
- Reverified after serial composition on October 22, 2026: 103 Rust integration tests, nineteen Unix
  terminal suites (including system `less` and Vim), Clippy, formatting, and all-target
  builds and rustdoc with warnings denied. Actual platform coverage is macOS;
  see the progress log for evidence.

## Completed REPL foundation — R1–R6

The original ready queue is complete. Preserve these outcomes while implementing
the next phase; acceptance criteria remain useful regression boundaries.

### R1 — Paging and long output

Status: Complete — October 20, 2026. `(page value)` / `repl.page`, host presentation
events, configured pager execution, terminal restoration, and plain fallback are
implemented and verified. Automatic paging remains unimplemented by choice.

Make long help, inspection, and retained results pleasant to read.

- Add an explicit way to page a value or formatted document using the existing
  printer and live result references. Document the chosen command/helper.
- Respect a configured pager and sensible terminal defaults. Support executable
  arguments without constructing shell commands from values or filenames.
- Restore the prompt, terminal state, and unfinished input after pager exit,
  cancellation, launch failure, or early pipe closure.
- Keep redirected/noninteractive output usable; never unexpectedly launch a pager
  from a script or piped REPL. Automatic paging, if added, must be configurable.
- Verify the terminal/process boundary with fixtures and a real PTY check.

First bounded increment: the presentation boundary and explicit paging of help,
inspection, or a previous result, with plain-output fallback.

### R2 — External editor round trips

Status: Complete — October 21, 2026. `,edit`, `,edit last`, and `,edit draft`
return source to an editable prompt for explicit submission. Editor/process and
code failures retain recoverable drafts; the full gate and system Vim passed.

Compose a larger expression in the user's editor and return to the live session.

- Honor `$VISUAL` / `$EDITOR`, including executable arguments and paths with spaces.
- Allow editing a fresh draft and reusing a previous input where practical.
- Submit the returned buffer through the existing session input boundary so
  earlier locals, macros, host objects, and source diagnostics keep working.
- Avoid reentering the evaluator from a native callback. Make evaluation/cancel
  behavior explicit and preserve recoverable drafts after editor failures.
- Verify successful editing, unchanged/cancelled buffers, editor failures, and
  expression errors without losing the current session.

### R3 — Reload and startup-tool workflow

Status: Complete — October 21, 2026. Runtime module reload preserves old references
and restores the old cache binding on failure. File/chunk loading and live-scope
startup-tool loading are explicit; metadata refresh, guards, and full gate passed.

Support the ordinary edit/load/explore loop for Lua/Fennel modules and `.repl.fnl`.

- Make loading/reloading a named module or source file explicit and documented.
- Refresh completion/help metadata where the supported registration API permits it.
- Explain module-cache behavior and existing local references: old aliases must
  not silently be described as pointing to a newly loaded function.
- Preserve the session on reload failure and state which prior effects remain.
- Keep extension-name collision checks. Replacement needs a deliberate API;
  unsupported replacement can be reported clearly instead of bypassing validation.
- Test both source languages, repeated reloads, errors, and retained references.

### R4 — Source lookup and discovery

Status: Complete — October 21, 2026. Source helpers and a safe `,find` use retained
versioned snapshots/read-only function information. Bounded raw doc search includes
Rust types/members. Native, expired, location-only and unavailable cases are explicit.

Make the environment easier to explore from the prompt.

- Provide reliable function definition/source lookup for supported Fennel values;
  investigate the current native `,find` path rather than assuming it works.
- Offer a useful search over loaded helpers and their docs without executing
  candidate functions or userdata getters.
- Include Rust object/member metadata in discovery. Identify native bindings
  honestly when no language-source location is available.
- Reuse the diagnostic source registry and shared metadata where appropriate.
  Keep macro/form documentation distinct from ordinary value lookup.
- Verify aliases, Unicode names, unavailable/expired source, and native bindings.

### R5 — Configurable value rendering

Status: Complete — October 21, 2026. VM-wide depth/display-length defaults and
explicit rendering, inspection, and paging overrides preserve live results.
Unicode truncation, documents, cyclic/large values, nested Rust handles and the
full gate passed. Limits cap presentation, not formatter traversal/allocation.

Keep useful values readable as data and object handles become larger.

- Support documented depth/length controls and a way to request more detail.
- Make truncation clear while preserving the actual retained value and identity.
- Apply consistent rendering to ordinary values, help/inspection, and paging.
- Preserve nil/false/multiple-value behavior, result numbering, and bounded history.
- Exercise large/cyclic tables, nested userdata, and Unicode without adding
  speculative formatting features or expensive snapshots during completion.

### R6 — Embedding and local distribution polish

Status: Complete — October 21, 2026. Public API ownership/error/teardown guidance,
script-to-workspace host example, and local build/copy walkthrough are verified.
A fresh offline release build, relocated executable, public examples, API docs,
and full gate passed on macOS arm64. All ready items are complete; pause the cadence.

Make the existing work straightforward to reuse and run locally.

- Review the public runtime/session/object/presentation interfaces against the
  embedding examples. Explain ownership, teardown, interruption, and error behavior.
- Keep provider-specific dependencies outside the generic interpreter.
- Add a focused script example and an embedding walkthrough using the finished
  editor/reload/presentation facilities where appropriate.
- Verify clean local builds, examples, and the documented checks. Record actual
  platform coverage rather than claiming untested Windows/non-Unix behavior.
- Leave project naming, repository creation/moves, publication, and releases to
  an explicit later decision. This remains the existing local spike directory.

## Script runner — directly requested October 21, 2026

### S1 — Stdin, inline code, and executable scripts

Status: Complete — October 21, 2026. Explicit stdin/inline/file source selection,
extensionless Fennel and explicit Lua overrides share the script evaluator. Real
shebang/EOF/input/SIGINT checks and the full gate passed. The cadence stays paused.

- Explicit `-` executes stdin as one whole chunk, retaining piped REPL behavior
  when no source is selected. `-e CODE` executes inline code with program stdin free.
- Extensionless paths default to Fennel. Explicit language selection supports Lua
  and overrides suffixes without introducing an interactive Lua frontend.
- Preserve exact script arguments, no-init/no-return-print behavior, structured
  source labels/coordinates, return identities/arity, module cwd and cancellation.
- Verify actual executable shebangs, terminal EOF/input/SIGINT boundaries, focused
  CLI/runtime cases and the full existing gate. Document modes and update handoff.
- Do not resume the cadence, begin deferred tracks, or expand into import-path,
  toolbox, compile/check CLI, package-management or run-then-REPL work implicitly.

### S2 — Script-local module resolution

Status: Complete — October 21, 2026. Scoped script-target lookup supports runtime
and macro imports, package modules and normal fallback without editing path strings
or cwd. Error/interruption cleanup, caches, source snapshots, actual executable/
embedding paths, and the full gate passed. The cadence remains paused.

- File scripts resolve sibling Lua/Fennel modules and macro imports independently
  of launch cwd, including qualified names and package init modules.
- Keep loaded/preload precedence and normal path fallback, explicit language
  priority, unchanged cwd/data-file I/O and stable diagnostic source identity.
- Resolve symlink targets consistently and treat path punctuation literally.
- Scope automatic roots to file execution, unwind on failure/interruption, and
  preserve existing cache/user path changes and non-file frontend behavior.
- Verify CLI/embedding/process paths and run the full gate before acceptance.

### S3 — Run then inspect with `-i`

Status: Complete — October 21, 2026. File/stdin/inline scripts can hand live returns
to the same-VM Fennel REPL. Nil/false/arity, native object identity, startup and
output ordering, terminal EOF/input/SIGINT transitions and the full gate passed.
The cadence stays paused.

- Accept `-i` before a file/stdin/inline source; enter the Fennel frontend only
  after successful script execution and output drain, in the same Runtime.
- Expose the first live return as `workspace` and all returns as packed
  `script-results` with exact `.n` arity, preserving nil/false, closures and identity.
- Seed bindings before normal REPL startup without consuming result numbers;
  preserve script-private locals/macros, argv, scoped module roots and failures.
- Reuse the handoff in the public embedding example. Verify completion/help/
  inspection/source, actual terminal stdin/EOF/signal handoff, focused CLI cases,
  embedding behavior and the full gate. Document pipeline and import scope limits.
- Do not resume the cadence or start other runner/deferred scope implicitly.

### S4 — Compile-only script checks with `--check`

Status: Complete — October 21, 2026. File/stdin/inline checks compile without
calling the runtime body, preserving diagnostics and scoped macro lookup. CLI/API
non-execution, compiler effects/interruption, terminal EOF and the full gate passed.
The cadence stays paused.

- Accept `--check` before file/stdin/inline sources with existing language overrides,
  extensionless/shebang rules and option boundaries. Require a source; reject `-i`.
- Parse/compile the whole source without calling its runtime body, loading startup,
  consuming program input, or opening a prompt. Quiet success 0, diagnostics 1,
  Unix compiler interruption 130; preserve names/coordinates and native globals.
- Fennel uses real macro expansion and scoped sibling macro imports. State clearly
  that compile-time code executes and retains effects/caches. Do not claim a
  sandbox, recursive runtime dependency validation or runtime/type correctness.
- Expose matching embedding checks without replacing arg or exporting runtime
  bindings. Preserve existing execution/session behavior and diagnostic boundaries.
- Verify CLI/API cases and actual terminal EOF/input/signal boundaries, then the
  full gate. Document behavior/limits and record the durable handoff.

### S5 — Emit Lua source with `--compile`

Status: Complete — October 21, 2026. File/stdin/inline compilation emits validated
Lua with compiler messages isolated on stderr in the Unix CLI. API bytes/returns,
macro roots, executable artifacts, EOF/signals/closed pipes and the full gate passed.
The cadence stays paused.

- Compile a file/stdin/inline Fennel chunk to validated Lua source on stdout,
  without calling its runtime body or loading startup/history/paging.
- Require a source; always read Fennel regardless of suffix and reject `-i`,
  `--check` and `--language lua`. Preserve option boundaries and source diagnostics.
- Keep compiler messages/output on stderr, emit code only after success, handle
  pipe/write failures, and preserve compiler cancellation with exit 130 on Unix.
- Reuse check compilation, macro lookup/expansion, globals and effects/caches;
  expose host-owned byte-returning file/source APIs without redirecting host I/O.
- Explain output's Lua 5.4 compatibility, unbundled runtime modules/host globals,
  source-versus-output module roots and Unix CLI output-isolation limitation.
- Verify executable artifacts, returns/args/nil/false/bytes, macro paths, terminal
  EOF/signals/output boundaries, focused CLI/API cases and the full gate.

### S6 — Named compiler output with `-o FILE`

Status: Complete — October 21, 2026. Named file/stdin/inline output uses adjacent
staging and atomic replacement, retaining destinations on compile/cancellation/
staging-write errors. Permissions, aliases, commit validation and the full gate
passed. The cadence stays paused.

- Add `-o FILE` / `--output FILE` before the source, requiring `--compile`; keep
  file/stdin/inline modes, `-o -` stdout, option boundaries and compiler stderr.
- Stage completed Lua beside the output and atomically replace only after successful
  compilation/drain/write. Preserve existing permission bits; document new-file mode.
- Retain old destinations on compile/cancellation/write failure; clean staging files.
  Reject absent parents, read-only/nonregular/final-symlink targets and input aliases.
- Keep compiler APIs and runtime/module semantics unchanged; artifact destination
  management belongs to the executable. Recheck the destination at commit.
- Verify real named artifacts, bytes/permissions/replacement, error and interruption
  rollback, actual partial staging writes, terminal EOF and destination changes,
  stdout compatibility, focused checks and the full existing gate.

## Deferred — explicit user reopening required

These remain on the list and are excluded from automatic implementation, even
after the ready queue is finished.

### D1 — Lua wrapper agent plugin

Use the separately maintained `claude-wrapper-lua` and `codex-wrapper-lua` public
APIs. Do not edit those checkouts or substitute agent-chat-core. Desired eventual
surface: sessions, immediately returned job handles, status, inspection, results,
and supported interactions, with honest capability reporting.

See [the bounded compatibility findings](docs/agent-plugin-spike.md). The embedded
VM is Lua 5.4; the installed luv was built for standalone Lua 5.5. Matching native
module support and event-loop ownership still need a design. The inspected wrapper
version supports one-shot/streaming calls and cancellation; native conversation
sessions, resume, and input requests must follow actual upstream capabilities.

### D2 — Native modules and event-loop integration

Choose compatible Lua/native-library packaging and how asynchronous callbacks
progress while terminal input is waiting. Treat this as a general host capability
with explicit ownership and shutdown, useful to more than agent libraries. No
global installations, Lua-version switch, or C-loading policy change is implied
by the ready queue.

### D3 — Connected editors / JeeJah / nREPL

Investigate reuse before implementing another editor protocol. The eventual
adapter should reuse this runtime's evaluation, completion, metadata, diagnostics,
and interruption, while retaining a good terminal experience.

References: [JeeJah README](https://git.sr.ht/~technomancy/jeejah/blob/HEAD/README.md)
and [implementation](https://git.sr.ht/~technomancy/jeejah/blob/HEAD/jeejah.fnl).
The inspected code uses LuaSocket, has an interrupt stub, and its README requests
a new maintainer. Compatibility and client behavior need qualification before
claiming editor support. Native dependency and event-loop work is still relevant.

### D4 — Interactive Lua frontend

Lua scripts already work. A Lua REPL needs its own completeness, scope,
completion, highlighting, and diagnostic behavior while reusing host services.
Do not bolt a syntax switch onto the Fennel frontend without that design.

## Implementation workflow and scheduling

The user resumed this chat's existing heartbeat on October 22 at a 30-minute
interval, named Fino development. Complete one coherent chunk per interval;
finish longer work before admitting another chunk. The interval is not a deadline.
Resume partial work first and keep the durable handoff current.
The cadence was paused October 22 after completing the initial bounded queue.
The user subsequently resumed it for the P5 local onboarding/distribution slice,
now completed and verified. Following its completion pause, the user selected
script-function help metadata and explicitly requested the 30-minute cadence be
active again. Row 8 and the read-only review are verified; the user subsequently
approved the three ranked next choices above. That bounded queue completed
October 22; the cadence was paused with settings retained. Automatic review
rejected deletion as conflicting with the active-cadence request; the explicitly
authorized completion pause was applied instead. On October 23 the user requested
the next few items and re-enabled scheduling. C1 completed, and the user later
paused the cadence. On November 5 the user resumed it and selected task-runner-
first direction: T1, then the retained C2/C3 support work, is the current queue at
the same 30-minute cadence. T1/C2/C3 completed November 5 with fresh gates.
The cadence paused with settings retained, then the user resumed it and selected
FL1 on November 6. That milestone completed with its fresh full gate; stop
implementation here pending a new scope selection.
Broader planned phases and deferred tracks do not trigger new implementation
automatically.
On November 6 T2–T4 completed and paused, then Josh selected TR1–TR3 and
explicitly re-enabled this 30-minute cadence. The current queue above is the
authoritative next work; older queue-specific pause instructions are historical.

1. Read this file, the progress log, applicable instructions, and the current
   source. Reconcile any unfinished increment and preserve user edits.
2. Resume unfinished work first; otherwise choose the next authorized ready item.
   Keep one coherent, reviewable increment active, with no overlapping edits,
   checks or duplicate operations. Broader product direction does not authorize
   implementing an entire planned milestone in one unbounded run.
3. Use the current task's authorized execution tools. The Due source trial is
   disabled by the user's replacement AGENTS.md instructions: do not read/run its
   reporting or A/B workflow unless explicitly requested. Direct work remains the
   default here; follow current delegation constraints if delegation is authorized.
4. Run relevant behavior checks. Changes at terminal/process boundaries need a
   meaningful PTY/fixture check. Before accepting a completed milestone, run:

   ```sh
   cargo test --offline --locked
   cargo clippy --offline --locked --all-targets -- -D warnings
   cargo fmt --check
   cargo build --offline --locked --all-targets
   RUSTDOCFLAGS='-D warnings' cargo doc --offline --locked --no-deps
   python3 tests/terminal_pty.py
   python3 tests/terminal_output_pty.py
   python3 tests/cli_signal_policy_probe.py
   python3 tests/cli_signals_pty.py
   python3 tests/live_pty.py
   python3 tests/objects_pty.py
   python3 tests/diagnostics_pty.py
   python3 tests/paging_pty.py
   python3 tests/editor_pty.py
   python3 tests/loading_pty.py
   python3 tests/discovery_pty.py
   python3 tests/rendering_pty.py
   python3 tests/embedding_pty.py
   python3 tests/runner_pty.py
   python3 tests/resolution_pty.py
   python3 tests/inspect_runner_pty.py
   python3 tests/check_runner_pty.py
   python3 tests/compile_runner_pty.py
   python3 tests/reporting_pty.py
   python3 tests/schema_pty.py
   python3 tests/project_pty.py
   python3 tests/composition_pty.py
   python3 tests/process_pty.py
   python3 tests/build_pty.py
   python3 tests/onboarding_pty.py
   python3 tests/script_metadata_pty.py
   python3 tests/cli_output_pty.py
   python3 tests/version_pty.py
   python3 tests/process_output_pty.py
   python3 tests/fs_pty.py
   python3 tests/cli_design_probe.py
   python3 tests/lua_test_design_probe.py
   python3 tests/lester_design_probe.py
   python3 tests/testbuilder_design_probe.py
   python3 tests/provenance_probe.py
   python3 tests/acceptance_optimization_probe.py
   python3 tests/testing_functions_probe.py
   python3 tests/testing_tasks_pty.py
   python3 tests/testing_fennel_project_pty.py
   python3 tests/testing_delivery_pty.py
   python3 tests/starter_source_pty.py
   python3 tests/starter_project_pty.py
   python3 tests/starter_test_pty.py
   python3 tests/starter_build_pty.py
   python3 tests/starter_build_tasks_pty.py
   python3 tests/starter_verify_pty.py
   python3 tests/starter_verify_tasks_pty.py
   python3 tests/starter_delivery_pty.py
   python3 tests/cli_pty.py
   python3 tests/development_tasks_pty.py
   python3 tests/development_build_pty.py
   python3 tests/development_test_pty.py
   python3 tests/development_defaults_context_probe.py
   python3 tests/development_defaults_pty.py
   python3 tests/development_verify_pty.py
   python3 tests/development_verify_tasks_pty.py
   python3 tests/json_design_probe.py
   python3 tests/json_pty.py
   python3 tests/report_json_pty.py
   python3 tests/fennel_project_pty.py
   python3 tests/toml_design_probe.py
   python3 tests/toml_compat_probe.py
   python3 tests/toml_kinds_probe.py
   python3 tests/toml_keys_limits_probe.py
   python3 tests/toml_api_probe.py
   python3 tests/toml_diagnostics_probe.py
   python3 tests/toml_workspace_pty.py
   python3 tests/toml_delivery_pty.py
   ```

   Include new relevant suites as they are added. Separate newly executed checks
   from inherited evidence; never mark incomplete work as verified.
5. Update `docs/progress.md` with the timestamp, item, resulting behavior, changed
   files, actual checks, decisions, blockers, and the next bounded step. Update
   milestone status only when its acceptance criteria are met.
6. Use branch -> work/verify -> Claude kit review -> commit -> merge -> push for every coherent
   interval chunk. Inspect status/diffs, main, origin and tracking state first;
   reconcile remote history without overwriting local work. Create a descriptive
   work branch from current main before changing files, or resume the branch
   belonging to the unfinished chunk. Preserve unrelated user edits and avoid
   switching branches when that would disturb them. Stage an explicit reviewed
   file list including the progress checkpoint and actual verification results.
   Review the commit and merge the verified chunk into main, then normally push
   main to origin. Use a fast-forward merge when possible; if the base changed,
   verify the resulting integration before pushing. Do not introduce a PR/approval
   dependency unless repository rules require it. No empty commits for unchanged
   intervals, force pushes, history rewriting, automatic conflict resolution or
   unrelated staging. Unfinished or failing work stays on its work branch; a
   labeled checkpoint may be pushed there, but is not merged as verified work.
   A verified bounded chunk may merge while its larger milestone remains partial;
   milestone acceptance still requires the full gate. Record the work branch,
   commit, merge outcome and pushed ref/status in the interval report.

   Bootstrap exception: initial inspection on November 5 found local main without
   commits/upstream and origin without branches. Recheck that state; if still empty, create a bootstrap
   work branch, review/commit the initial project snapshot (source, manifests/
   lockfile, docs, examples, tests, Lua libraries and vendored sources/notices),
   and establish main from that commit as the first integration, then push with
   upstream tracking. Exclude ignored build artifacts/caches and unrelated files.
   Subsequent task work follows the normal branch/merge cycle. If checks or Git/
   auth/network operations fail, preserve work/commits and report actual results;
   never describe a failed check, unmerged branch or unpushed commit as complete.
7. Report concise progress in this chat with Done, Next, Blockers, Decisions and
   Snippet. Done includes actual verification; Snippet shows recent real work
   (label proposed syntax explicitly). Preserve partial work when blocked and
   advance an independent authorized item only when safe. Finish the agreed
   increment with a clear checkpoint; do not start deferred tracks or change
   scheduling merely because a roadmap item exists. Include the branch, commit,
   merge and push result (or why no commit was needed). Pause this cadence when the
   authorized queue is complete or a genuine architecture/permission decision
   blocks progress; do not begin deferred tracks to fill intervals.

Implementation scope remains local code, tests and documentation in this project
as directed by the user. Changes to this chat's cadence are authorized by the
October 22 interval request. Local work branches, commits, verified merges into
main and normal pushes to the existing private Fino remote are authorized by
the November 5 instruction. Do not create/
move repositories, modify unrelated projects or schedules, publish releases,
deploy, install global packages, or spend agent-provider turns as part
of it. Honor later direct user instructions and pauses.
