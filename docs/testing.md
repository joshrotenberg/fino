# Ordinary Fennel test tasks

TR2 is accepted. The [runnable example](../examples/testing/README.md) covers the
ordinary caller, both project forms and explicit compiled delivery. The sections
below retain the initial requirements and qualification history, followed by the
implemented contracts and final acceptance evidence.

TR2-A begins with source qualification for a project-owned test caller. The first
suite will exercise report.summary.count, an existing ordinary Fennel function
used by the reporting command. Cases cover empty input, trailing and missing
newlines, multibyte input and invalid arguments. A deliberately incorrect expected
count must fail, then pass after correcting the assertion.

## Caller and ownership requirements

The proposed example lives under examples/testing with an ordinary suite module,
a reusable test_tools.check function and a thin task presentation function. The
data function accepts explicit named test functions or instances in the qualified
engine's supported representation. It returns one editable result containing
counts and per-case failure data, retaining suite/function identities where
exposed. The engine's source API will determine the precise result contract.

Suite import and execution occur inside task bodies. Listing/help reads task
metadata independently of optional engine files and test execution. Assertions
belong to the reused library. The presentation wrapper owns the success summary
and ordinary status-1 failure. The reusable function returns expected assertion
failure data for direct calls and live inspection.

Engine qualification must establish globals and module-cache effects, explicit
case selection, deterministic order, output ownership, host exit behavior,
assertion failures versus unexpected errors, and actual native interruption with
recovery. The caller owns output configuration and cleanup. Existing runtime
cancellation boundaries govern execution and earlier effects remain available.
An engine that captures an interruption needs a compatible bounded invocation
boundary before adoption. Qualification will choose or reject an engine before
the caller's exact API is implemented.

Delivery uses a project-local pinned pure-Lua source tree with its exact upstream
license and content evidence. The source tree must run from another cwd and in a
relocated ordinary Lua fixture where compatible. A copied Fino binary supplies
the embedded-host proof. Future examples will document explicit dependency files
and preserve the normal Lua loaded/preload cache policy.

## TR2-A qualification checkpoint, November 6

The caller contract and raw-engine evidence are verified. Runner selection
remains open. TR2-B below records the subsequent Lester qualification.

| Candidate | Evidence | Outcome |
| --- | --- | --- |
| LuaUnit 3.5 | Single pure-Lua file, BSD two-condition license, explicit named instances and NIL output. Actual Fino/ordinary-Lua fixtures below | Reject the unchanged runner for direct-host adoption after diagnostic and native-error identity loss |
| Lester 0.1.5 | Single pure-Lua file, MIT, explicit describe/it functions and pattern filtering. Actual fixtures below | Reject the unchanged runner after missing-debug failure reporting, with tracebacks enabled or disabled |
| Busted | The reviewed rockspec requires lua_cliargs, luasystem, dkjson, say, luassert, lua-term, penlight and mediator_lua | Larger preparation/dependency surface than the initial project-local caller needs. Retain as a comparison, with engine compatibility unqualified |
| u-test | Source revision 113259fd238ec1684250da7dd3842e85616608d6 parses global argv on import and calls debug.getinfo while registering ordinary cases | Source-only rejection for this boundary. Runtime behavior remains unqualified |

The Busted comparison uses immutable Git blob
7e6e79c76f42ce8e2d6f67233b125f327f4c13be from its primary repository. Dependencies
were read from that exact rockspec. [Busted rockspec evidence](https://api.github.com/repos/lunarmodules/busted/git/blobs/7e6e79c76f42ce8e2d6f67233b125f327f4c13be)

LuaUnit is pinned at LUAUNIT_V3_5, commit
9678c933e71cb26adcdfa6cf1baceb926398eb48. The original luaunit.lua, LICENSE.txt and
README.rst have SHA-256 and upstream Git blob identities in the manifest. The
qualification probe also pins the manifest's digest. These are immutable baseline
files. Upstream describes a dependency-free single-file library with assertion
and runner APIs. Any future update requires fresh compatibility qualification.
The retained source and notices support reproducible review and relocation.
[Pin and content evidence](../vendor/luaunit/manifest.json), [upstream snapshot](https://github.com/bluebird75/luaunit/tree/9678c933e71cb26adcdfa6cf1baceb926398eb48)

### Actual observations

The raw probe compiles the real report.summary.count module to Lua, copies it and
the pin into an isolated temporary tree, and uses explicit named test functions
with the engine's NIL output. Lua/native search paths point only at copied files
or missing paths. Ambient Lua init/LuaUnit settings are removed. The same five
cases run in Fino's Lua 5.4 and ordinary Lua 5.5. A wrong line-count assertion
fails, then passes after correction in a fresh runner. Empty input, missing and
trailing newlines, multibyte byte counts and invalid text arguments are exercised.
Prior case effects and explicit case order remain visible.

- Import replaces the shared os.exit function. Normal require caching retains
  the module and replacement. Clearing its loaded entry and importing again
  wraps the previous exit function again. Assertion globals remain unexported.
- The no-command-line-parsing entry returns a failure count and allows quiet
  explicit case selection. Its result nodes retain assertion text in ordinary
  Lua. In Fino, a failed assertion becomes an ERROR node with the message
  `error in error handling`. The error handler's debug.traceback call needs the
  unavailable debug global.
- Throwing an original table error loses its identity in both hosts. Ordinary
  Lua stores a rendered string. Fino stores the error-handler failure string.
- Reusing a runner after a completed suite throws on a nil currentClassNode in
  both hosts and leaves its registration active. The raw fixture explicitly
  unregisters that instance and uses a fresh runner for the corrected suite.
- The documented parsing entry captures arg at module import. In a separate
  process, replacing arg afterward still lets the old invalid option print
  usage and exit with native status 255 before any test body or caller cleanup.
- An embedding fixture delivers an actual native Interrupted value through a
  Rust callback. The raw runner converts it into the same error-handler string,
  then executes the next case. A retained reference proves the original typed
  error arrived. A later runtime operation succeeds with earlier effects intact.

The native cancellation result rules out adopting this unchanged runner for the
selected live reusable caller. The caller still needs useful assertion data and
unchanged unexpected/native error propagation. Another engine can supply that
boundary through its supported API, subject to the same actual tests.

Run the offline qualification checks after building Fino

```sh
python3 tests/lua_test_design_probe.py
cargo test --offline --locked --test lua_test_qualification
```

The Python probe deliberately asserts the retained baseline hazards. It belongs
in the full gate as a regression/evidence check. Public caller, task, live REPL,
copied executable and final artifact acceptance remain later TR2 work.

## TR2-B Lester qualification checkpoint, November 6

Lester 0.1.5 is pinned at 334482cba6d7938c7f98ade951017e0d9ee7ecec, the upstream
October 18, 2023 release commit. The original library, MIT license, README and
test suite remain byte-identical. SHA-256/upstream Git blob identities cover all
four files, and the probe pins the manifest digest. Its age and small footprint
are maintenance tradeoffs. The pin supplies a reproducible baseline for future
comparison. [Content evidence](../vendor/lester/manifest.json), [upstream snapshot](https://github.com/edubart/lester/tree/334482cba6d7938c7f98ade951017e0d9ee7ecec)

tests/lester_design_probe.py relocates those files, the real compiled Fennel
summary module and the raw fixture. Eight external processes cover default,
quiet/no-trace, successful exit and failed exit modes in Fino Lua 5.4 and
ordinary Lua 5.5. Ambient init/engine settings and native/checkout search paths
are excluded. Each case mode deliberately fails a line count, then corrects it
with a fresh engine. Explicit order, prior effects, filter selection, disabled
cases, original module caching and fresh private state are checked.

- Import preserves the global environment and the original print/os.exit
  functions. Normal require caching shares the private counters/configuration.
- A passing case runs in Fino. Both default and no-trace failed cases throw on
  debug.getinfo during failure presentation. The no-trace setting only avoids
  the separate debug.traceback handler. describe cleanup is skipped when that
  error escapes, so the corrected proof uses a fresh module instance.
- Ordinary Lua retains the intentional assertion message and runs later cases.
  Fino retains effects through the failing case and aborts its describe block.
- Quiet mode prints progress characters, failure names and summaries. The it
  function returns zero values. report prints aggregate text and returns a
  boolean. Structured per-case failure data and caller-selected output sinks
  would require another boundary.
- With tracebacks disabled, unexpected table/string errors become formatted
  failures in ordinary Lua. The table's tostring handler runs. In Fino these
  paths fail in the same missing-debug reporter.
- Explicit exit ends its owning process with 0 after success and 1 after a
  failure. Caller code after exit stays unexecuted. The reusable caller needs
  to own that presentation/status boundary.

The Rust embedding fixture delivers actual native Interrupted for both traceback
settings. An inner protected call observes the replacement missing-debug string
while retaining a separate reference to the original typed error. Later cases
stay unexecuted and earlier effects remain. An uncaught invocation still becomes
typed Interrupted through Runtime's existing cancellation policy. The next
runtime operation recovers. This distinction is checked directly. Lester's raw
failure-presentation API remains incompatible with the selected reusable caller.

The u-test source comparison used its immutable revision and identified eager
argv handling plus mandatory debug access during registration. The library was
reviewed as a source-only comparison. [Reviewed u-test source](https://github.com/IUdalov/u-test/blob/113259fd238ec1684250da7dd3842e85616608d6/u-test.lua)

Run the offline baseline checks

```sh
python3 tests/lester_design_probe.py
cargo test --offline --locked --test lua_test_qualification
```

## TR2-C selected Builder boundary, November 6

Select the standalone Test.Builder module from lua-TestMore revision
f770bd642bac24d381d648ffec330c1f9e1110e5, January 3, 2026, in its 0.3.7 lineage.
The original module, MIT/X11 COPYRIGHT, README, CHANGES, Builder documentation
and release rockspec carry SHA-256/upstream Git blob identities. Its single
module has the standard Lua dependency surface used by the qualified hosts.
The upstream snapshot includes a Lua 5.5 support update. Pinning this commit
keeps upgrades explicit. [Content manifest](../vendor/testmore/manifest.json), [primary project](https://fperrad.frama.io/lua-TestMore/), [immutable source](https://framagit.org/fperrad/lua-TestMore/-/blob/f770bd642bac24d381d648ffec330c1f9e1110e5/src/Test/Builder.lua)

### Stream ownership and the compatibility patch

The host owns standard-stream buffering. The derived module removes exactly the
two import-time setvbuf calls on stdout/stderr. The remaining source is identical
to the pin. Original bytes, a canonical unified diff, the derived module and
relationship hashes are retained. scripts/testbuilder_compat.py reconstructs
the source with git apply and enforces the exact two-line scope. Git is a
development-time verifier. Runtime delivery uses the derived Lua file and its
complete upstream/notice/patch evidence tree. [Reviewed patch](../vendor/testmore/compat/host-streams.patch), [relationship manifest](../vendor/testmore/compat/manifest.json)

Use engine.create() for each operation, then bind output, failure_output and
todo_output to a caller-owned capture writer before invoking any assertion or
plan method. The writer appends complete chunks to an editable table and returns
itself. Writer exceptions propagate unchanged. Upstream's puts ignores a writer's
returned nil/error pair, so the selected capture writer raises on failure.
External presentation belongs to the separate task wrapper, with write/flush
errors checked at that boundary.

### Ordinary case and live-data model

Each selected case is an ordinary named function taking the actual builder.
Expected assertions call builder:ok(condition, label). False conditions update
its assertion state and emit captured diagnostics. Ordinary thrown errors remain
unexpected and propagate. The engine owns assertion accounting, subtest grouping,
plans and TAP rendering. The caller selects explicit cases and invokes their
functions serially through subtest.

The operation retains the original root builder/data, the original case functions,
the actual child data tables captured during each case, and the output chunk
table. Root counts describe completed cases. Each child's count describes
assertions. Workspace helpers read these live values. A fresh factory instance
keeps repeated checks independent while ordinary require caching retains the
module. The shared new() singleton is an explicit lower-level API.

On an unexpected case error, subtest restores parent data and rethrows the original
value. Its parent child_name remains active and the child remains unfinished.
The caller propagates that error and abandons the failed operation. A later
check uses a fresh instance. Earlier effects and references retained by user code
remain inspectable. Explicit skip_all/BAIL_OUT retain their low-level exit behavior. The task wrapper
owns its normal success/failure presentation through the existing runtime boundary.

The public check/workspace/task function names and validated descriptor spelling
will be finalized in the next caller implementation slice. Suite setup and
optional requires belong inside task bodies so static help/listing stays inert.

### Verified qualification evidence

The relocated probe copies the complete selected pin/derived/notice tree, a
compiled real report.summary.count module and its fixture. Fino Lua 5.4 and
ordinary Lua 5.5 run without ambient init/native/checkout search paths.

- Five explicit cases cover empty input, line counts, multibyte bytes, trailing
  newlines and invalid text. The intentional wrong count fails, then the same
  functions pass with corrected expectations and a fresh root. Child/root data
  identities, edits, order, earlier effects and independent cached-module instances
  are checked. Captured engine output stays out of stdout/stderr.
- Unexpected hostile table, string, false and nil errors retain native-host
  identity through subtest. Parent data restores, later calls stay unexecuted,
  and incomplete child state is retained honestly.
- A writer that appends then raises preserves its error object and partial chunk.
  The builder count has already incremented while failure state remains unfinished.
  A nil-return writer demonstrates the upstream limitation behind the selected
  raising-writer contract.
- Four real pipe processes prove buffer ownership. The fixture selects full
  buffering on its own stdout, loads the module, writes a marker and blocks on
  input. Upstream makes the marker visible immediately. The derived module keeps
  it buffered until the fixture releases and flushes. Both hosts behave alike.
- Two separate exit processes prove explicit BAIL_OUT exits 255 before later
  caller code. The two API processes exercise all the live/data/error checks.
- A native Rust fixture injects actual Interrupted from a case body and an output
  writer. The same original Lua error value survives the engine boundary and
  downcasts to Interrupted in Rust. Parent/child data, partial output and earlier
  effects remain. Fresh protected operations recover with independent builders.

Run the focused checks

```sh
python3 scripts/testbuilder_compat.py
python3 tests/testbuilder_design_probe.py
cargo test --offline --locked --test testbuilder_qualification
```

TR2-C qualifies this bounded engine boundary. TR2 remains partial. Next implement
one project-owned ordinary Fennel test caller and genuine suite using the selected
module, preserving lazy setup and live results. Public task/REPL/copy delivery and
the fresh full acceptance gate follow that implementation.

## TR2-D1 ordinary caller contract

examples/testing/test_tools.fnl exports check(cases), taking exactly one nonempty
dense plain array of plain records containing exactly name and run. Names are
nonempty UTF-8 strings without NUL. Runs are actual functions. Duplicate names
retain their input positions. Validate the complete array and snapshot names/run
references before requiring the optional engine or invoking any case. Raw next/
rawget traversal and metatable rejection keep validation independent of getters,
iteration/length hooks and optional dependency availability. Validation raises a
usage error. Metadata mutation during execution affects the retained definition
reference while dispatch uses the validated snapshot.

check returns exactly one plain workspace containing builder, cases and chunks.
builder is the original per-operation Test.Builder object. Each ordered case
record retains name/run snapshots, definition pointing at its original input
record and data pointing at the actual child data table. chunks is the actual
captured output array. Expected false assertions continue through all cases and
return that workspace. Unexpected errors propagate with original identity, stop
later cases and retain earlier effects. Subsequent calls use fresh builders.

Three documented zero-input helpers use ordinary dot calls. stats() returns one
fresh count snapshot with success, total, completed, failed and assertions.
total counts current case records, completed reads the root builder's counter,
failed counts child is_passing=false values, and assertions sums child counters.
success requires the root's passing flag, all current cases completed and zero
failed children. The current live data drives every call. describe() formats
those counts. output() concatenates current chunks. Helpers perform memory reads
and formatting. Engine identities and historical data remain directly editable.
The workspace carries the engine's actual values alongside its computed views.

summary_tests.fnl exports cases(count), taking exactly one function. It constructs
five ordinary documented cases for empty input, missing/trailing newlines, UTF-8
byte counts and invalid text. Cases capture the supplied function. The invalid
input case recognizes that function's expected argument error and rethrows other
errors, including native interruption. Constructing the suite runs zero cases.

examples/test-summary.fnl is a zero-argument script that imports source-relative
testing modules and report.summary, calls the ordinary functions and returns the
workspace quietly. These modules live under the existing examples script root.
The optional engine uses ordinary package.loaded/preload and Lua search paths.
For checkout use, explicitly supply the qualified compat root via LUA_PATH. The
library changes neither cwd nor path/cache configuration. Fixtures may explicitly
copy Test/Builder.lua beside the script or preload the same qualified source.
Explicit package preparation and task registration follow in later slices.

The task presentation function follows later. It will own checked output and
ordinary failure status. D1 establishes quiet data-returning source functions,
metadata, direct script and public embedding behavior.

## TR2-D2 task presentation and static registration

test_tools.run(cases) delegates the same exact one-argument validation to check.
It executes cases once, retains that original workspace and reads its current
stats/description. Expected failure raises the description before wrapper output,
giving the CLI status 1. Success writes exactly the description plus newline to
io.stdout, checks the write, checks flush and returns the same workspace as one
value. A failed write or flush raises its returned error value, with an explicit
fallback message when that value is nil. Unexpected thrown values, including
native interruption, propagate unchanged. Closed readers follow the task-output
failure policy and exit 1. Earlier case effects and partial native output remain.

testing.tasks.test() accepts exactly zero arguments, validates before importing
dependencies, then lazily requires test_tools, summary_tests and report.summary.
It calls the existing cases(count) factory and run(cases). Import defines only
the function. This gives ordinary scripts/require calls the same task function
and successful live return as project invocation.

examples/testing/fino.toml registers test with module testing.tasks, function test
and zero display arguments. Paths are ["..", "../../vendor/testmore/compat"],
anchored at the resolved manifest directory. They select the examples source
root and the qualified optional engine. Static help/listing reads metadata before
VM/task/dependency/startup setup, including when module/engine directories are
missing. Relative user data still uses caller cwd. Script/REPL project selection
retains its explicit opt-in behavior. The quiet data-returning entry keeps its
existing status-0 expected-failure contract.

Successful task -i and public embedding retain the actual returned workspace.
Failed task invocation follows existing status-1/130 handling and its existing
interactive-entry policy. Executable Fennel task registration and complete
compiled/copied dependency delivery follow as separate TR2 slices.

## TR2-D3 executable Fennel registration

The opt-in example is examples/testing/fennel/fino.fnl, separate from the static
manifest. Its version-1 config declares literal paths ["../..",
"../../../vendor/testmore/compat"], selecting the same examples modules and
qualified engine relative to its canonical manifest root. It has one ordinary
documented test closure with empty display args. The closure validates exactly
zero arguments before requiring testing.tasks, then delegates directly to that
module's existing test function. Explicit nil/false/--help are arguments and fail
validation. The facade adds no output or result transformation.

Config setup constructs tables/functions only. Listing/help evaluates this trusted
Fennel setup under the existing executable-config policy, with no task dispatch,
optional imports, input reads, tool probes or startup. The static TOML query
contract remains unchanged. Task execution inherits existing checked summary,
failure/status-1, native interruption/status-130 and live workspace/helper identity
ownership. Caller data paths remain caller-relative. Normal cache/preload rules,
argv restoration, explicit project selection and nearest discovery remain owned
by the project loader. No new project format or runtime API is required.

The executable form was one bounded TR2 slice. Compiled/copied delivery and final
acceptance followed in TR2-D4 below.

## TR2-D4 explicit delivery boundary

The portable artifact mirrors the relevant checkout layout. Compile exactly
test-summary.fnl, testing/test_tools.fnl, testing/summary_tests.fnl,
testing/tasks.fnl and report/summary.fnl under an examples directory, retaining
their relative module names and changing the suffix to .lua. Copy the unchanged
examples/testing/fino.toml so its literal paths still select those modules and
vendor/testmore/compat. Copy the complete vendor/testmore tree, including original
source, COPYRIGHT, documentation, immutable manifests, derived source and patch.
The runtime engine remains optional, project-owned and resolved by ordinary require.

An ordinary Lua host receives an explicit LUA_PATH containing only the artifact's
examples/?.lua and vendor/testmore/compat/?.lua, with no default-path expansion.
Lua interprets semicolons and question marks in package.path as syntax. The
relocation fixture therefore uses a simple directory symlink for its lookup
templates while retaining those literal characters in the real artifact name.
Path setup stays an explicit host responsibility.
Native module lookup and ambient init/Fennel paths are excluded in the delivery
fixture. A copied Fino can run the same Lua modules/scripts or dispatch the copied
static manifest. The existing executable fino.fnl remains source configuration
and is checked separately with the source example and copied Fino. No Lua project
config format or automatic bundling is introduced. Compiled artifact diagnostics
use Lua locations and normal emitted-Lua metadata behavior.

Source-copy and artifact-copy verification run from a separate caller cwd.
Only temporary example source copies are removed after compilation, then the
artifact is relocated. No checkout source is removed or moved. Every copied
Test.Builder pin/notice/patch file is checked byte-for-byte, and runtime engine
and patch hashes must match the relationship manifest. A copied Fino is checked
against its input executable and accompanied by notices for the four vendored
Fennel/Lua sources (Fennel, argparse, Lunajson and Tinytoml). This local fixture
does not establish release licensing or distribution readiness.

Quiet compiled data scripts retain expected-failure status 0. The ordinary task
wrapper and copied static task retain failed-assertion status 1, checked output,
actual successful workspace identities and editable helpers. Each invocation uses
a fresh builder. Unexpected errors and native host I/O remain host-owned. Fino's
protected execution retains typed interruption/status 130 and REPL recovery.
Ordinary Lua owns its process signals. No general asynchronous cancellation of
blocking native I/O is claimed.

### TR2 acceptance — November 6

The ordinary caller, real summary suite, quiet script, static TOML and executable
Fennel task forms, public embedding/live inspection and explicit portable delivery
are verified. The final gate passed all 59 listed commands plus both compatibility
reconstruction checks, with 191 Rust tests and one rustdoc example, strict Rust
checks, 42 PTY suites and 12 probes. The delivery fixture requires both actual Lua
hosts and checks their copied dependency/notice/patch bytes. It executes the exact
README stage block, rejects existing directories and broken symlinks before
mutation, then proves failure/correction, relocation and live compiled values.
It rejects missing/non-executable hosts and retains completed files after an
injected mid-stage compile failure.

The first delivery attempt failed because an absolute LUA_PATH contained literal
semicolon/question-mark characters. A simple explicit lookup symlink resolves
that standard path-template constraint. The original artifact path retains those
characters, spaces and Unicode. Evidence and the failed attempt are recorded in
docs/progress.md. TR2 acceptance covers these selected boundaries and host versions.
It does not establish all upstream test-engine APIs or release/platform readiness.
TR3's starter design follows as the next selected increment.
