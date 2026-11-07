# Copyable Fennel starter — TR3 contract

TR3-A selects the design below. TR3-B implements the source tool, ordinary cases
and frozen fresh-copy recipe under examples/starter. TR3-C1 adds executable
project setup plus ordinary run/check tasks. TR3-C2 adds ordinary test/run-test and
lazy zero-argument test registration. TR3-C3A adds ordinary build/run-build and
TR3-C3B adds its lazy task. TR3-C4A adds ordinary verify/run-verify. TR3-C4B registers its lazy task.
TR3-D verifies the complete source-project and independent compiled-command
delivery. TR3 is accepted through the fresh full gate and review recorded in
docs/progress.md. The selected queue is complete pending new human scope.
The selected tool is `textstats FILE`, a small
whole-file byte/line/word counter with an editable returned row.

## Tool and reuse

Use the actual [report.summary](../examples/report/summary.fnl) counting/reading
functions. Preserve their byte, final-line and whitespace semantics. The starter
adds an ordinary documented textstats module with count(TEXT, LABEL), read(FILE)
and run(FILE). Each takes exactly its listed arguments. LABEL/FILE are nonempty
UTF-8 strings without NUL. Text remains a Lua byte string, including binary data.
Delegate text validation to the existing count function, preserving its expected
argument error so the existing suite can exercise the real dependency.
The new wrapper owns arity and LABEL/FILE validation. Empty, non-string,
invalid-UTF-8 and NUL labels/paths raise before file effects. Valid FILE inputs
reach summary.read and retain its native I/O errors. Invalid text retains
`summary.count expects text`. Wrapper arity/label/path errors name that wrapper's
request and are not promises about the dependency's error spelling.

count/read return exactly one original row from the dependency, augmented with
a documented zero-input describe closure. It reads that same mutable row's file,
bytes, lines and words fields and formats `FILE: N bytes, N lines, N words.`.
The dependency returns a plain mutable table. describe is the starter's added
closure. Editing fields is visible to it. It uses ordinary string.format on
the current fields, so missing/retyped numeric fields raise normal formatting
errors. It performs no reread, repair, default substitution or output.
read validates FILE before I/O and retains the dependency's binary-read/close
and native failure behavior. It reads the entire file into memory for this small
tool. Native blocking I/O retains its existing cooperative cancellation limits.

run calls read once, checks one stdout write of the description plus newline,
checks flush and returns that same row. Expected file/output failures raise through
the existing host boundary. Unexpected original error objects/interruption remain
original. The script entry validates exactly one positional FILE before calling
run. Names such as `--help` remain literal operands after the script/task boundary.
Zero/excess arguments fail before I/O. Source/task help remains available through
the existing interpreter/project metadata. Source scripts keep normal -i returns.

The test module constructs explicit ordinary name/run records through the
qualified [TR2 caller](testing.md). Start with testing.summary_tests.cases using
the actual textstats.count function, then append ordinary cases for mutable
descriptions and binary text/literal labels. Cases execute only when selected.
Test.Builder owns assertions, grouping/counts and captured TAP. Reuse the existing
check/run functions and actual workspace helpers/values.

Existing standard Lua string/table/io functions, fino.process and fino.fs supply
the remaining facilities. Compiler steps use explicit process.run cwd=ROOT,
following the existing compiler consumer's ownership pattern.
Reuse prepare.directories for explicit directory preparation. A build-local fixed
file-copy operation uses standard binary Lua I/O for its declared notice files.
This requires no additional library or Rust binding. There is no public copy API.

## Layout and explicit preparation

The source/config layout below is implemented. The task module currently exports
check/run-check, test/run-test and build/run-build. The config registers
run/check/test/build/verify. The module also exports ordinary verify/run-verify.

```text
examples/starter/
  fino.fnl
  NOTICE.md
  README.md
  src/main.fnl
  src/textstats.fnl
  tests/textstats_tests.fnl
  tasks/project_tasks.fnl
```

The README's explicit fresh-destination recipe copies that tree, then supplies
the following existing files. It rejects existing destinations and retains
partial effects after failure. It runs no network or package resolution.
Use the README's explicit Unix shell mkdir/cp recipe for this source-tree
preparation, copying the declared starter files and complete selected ten-file
vendor/testmore tree by explicit filenames. Verify
every selected file against the baseline tree and its content/relationship
manifests. This preparation is separate from the fixed-file build copies below.

| Prepared destination | Existing input |
| --- | --- |
| src/report/summary.fnl | examples/report/summary.fnl |
| lib/testing/test_tools.fnl | examples/testing/test_tools.fnl |
| lib/testing/summary_tests.fnl | examples/testing/summary_tests.fnl |
| lib/automation/prepare.fnl | examples/project/src/prepare.fnl |
| vendor/testmore/ | Complete selected source/license/docs/manifests/patch/derived tree |
| notices/FENNEL-LICENSE | vendor/FENNEL-LICENSE |
| notices/ARGPARSE-LICENSE | vendor/argparse/LICENSE |
| notices/LUNAJSON-LICENSE | vendor/lunajson/LICENSE |
| notices/TINYTOML-LICENSE | vendor/tinytoml/LICENSE |

The byte-reference baseline for these project-owned inputs is Fino commit
fbaeadf. This identifies the selected input versions even as later design/source
commits are added. Keep library bytes equal to that baseline in the preparation
fixture, and record their hashes. Test.Builder's immutable
revision/relationship hashes remain those in its current manifests. Source,
derived bytes, COPYRIGHT and patch evidence travel together. NOTICE.md identifies
that provenance and the local example's licensing limits. Fino's project license
and complete binary distribution licensing remain separate release decisions.

The config declares paths ["src", "tests", "tasks", "lib",
"vendor/testmore/compat"]. All are literal and relative to its resolved parent.
Those roots supply exactly textstats, textstats_tests, project_tasks,
report.summary, testing.test_tools, testing.summary_tests, automation.prepare
and Test.Builder. textstats uses report.summary. The case factory uses
testing.summary_tests, and project_tasks uses textstats/textstats_tests plus
testing.test_tools and automation.prepare inside execution. The selected engine
arrives through the explicit preparation recipe.
The single fino.fnl at this new example root avoids same-directory ambiguity.
Prepared source scripts run from src with their sibling modules, and a selected
project config supplies the test/task/library roots. Caller data paths retain
normal caller cwd. The checked-in unprepared example can list/help before its
optional libraries or Fino executable are available.

## Inputs and owning VM

The config captures its canonical parent directory from setup arg[0], using the
existing Unix loading context, and the literal tool name `fino`. Preserve literal
backslashes and the filesystem-root case. Task-time argv is a separate context.

| Task | Accepted positional arguments | Delegation |
| --- | --- | --- |
| run | Exactly FILE | textstats.run(FILE) |
| check | Zero, FINO, or FINO ROOT | project_tasks.run-check(FINO, ROOT) |
| test | Zero | project_tasks.run-test() |
| build | Zero, FINO, or FINO ROOT | project_tasks.run-build(FINO, ROOT) |
| verify | Zero, FINO, or FINO ROOT | project_tasks.run-verify(FINO, ROOT) |

Zero workflow arguments use captured defaults. One overrides only FINO, two
override both. Select by actual vararg count. Explicit nil/false and excess
arguments reject before optional imports. OS-facing strings must be nonempty
UTF-8 without NUL. Relative ROOT remains caller-relative. Executable paths with
a separator resolve against the effective child cwd, while bare names use its
PATH. Use an absolute FINO in reproducible copy/delivery fixtures.
Task help for check/build/verify states this executable-path base explicitly.

**ROOT selects filesystem targets, with the current VM owning test code.**
check/build operate on their literal ROOT tree. test() uses the source/test
functions selected by this Runtime's project roots and normal module caches.
verify uses those same live functions. A ROOT override never implies reloading
or replacing them. Selecting another project's code requires selecting its
config in the appropriate host/runtime. Document this in verify's task help and
direct API help, and test it explicitly with two distinguishable source trees.
Its returned aggregate records the actual FINO and ROOT strings, test-scope
"current-vm" and the original lexical test-function value. Its describe/task
summary must identify both the command ROOT and current-VM tests, including on
success. Thus the success flag describes the declared mixed-context workflow,
with no claim that an overridden tree's source functions were loaded for tests.

Setup defines strings/tables/functions, with optional requires inside task bodies.
Queries evaluate this trusted Fennel setup under the existing effect policy.
This starter's setup neither dispatches tasks nor initializes the optional test
engine, probes executables, changes parent cwd/env or runs startup. Ordinary
function metadata and the existing loader own help/source, argv and live identity.

## Ordinary workflows and results

The reusable project_tasks module exports check(FINO, ROOT), test(),
build(FINO, ROOT) and verify(FINO, ROOT). Import defines documented functions.
Validate full arity and OS strings before effects or optional imports. Preserve
earlier effects on failure and stop later steps. Unexpected errors and actual
Interrupted propagate, with a fresh later operation recovering normally.
Expected operational failures return their ledger/aggregate. A thrown exception
or Interrupted returns no ledger/aggregate. Earlier external effects and any
references already retained by ordinary user code remain, with no interrupted-
result registry or new retrieval promise.

### check

Check the following ten explicit files in order, including the source config and
the selected Lua engine. This is the complete declared list for this starter.

```text
fino.fnl
src/main.fnl
src/textstats.fnl
src/report/summary.fnl
tests/textstats_tests.fnl
tasks/project_tasks.fnl
lib/testing/test_tools.fnl
lib/testing/summary_tests.fnl
lib/automation/prepare.fnl
vendor/testmore/compat/Test/Builder.lua
```

For each, call process.run with [FINO, "--check", "--", SOURCE], cwd=ROOT,
inherited stdout/stderr and default EOF stdin. The Lua suffix retains normal
language selection. --check skips runtime bodies, while compile-time macros
retain their effects. It does not recursively verify additional require targets.
SOURCE/OUTPUT argv entries are the fixed ROOT-relative names in these tables.
Parent-side mkdir/io paths instead join literal ROOT once to the fixed relative
name. For ROOT="project", a child receives "src/main.fnl" with cwd="project",
while parent I/O uses "project/target/textstats/...". ROOT="." uses "./..." in
the parent. Preserve literal backslashes and native path semantics. The join for
ROOT="/" uses a single leading slash. Include a relative-ROOT fixture to prevent
accidental double prefixing in child argv.
Keep trailing slashes literal. For ROOT="project/", parent paths can contain
"project//target/...", with ordinary native resolution. Record exactly the
provided root and constructed paths, preserving the distinction between parent
paths and child-relative argv. Cover '.', absolute and trailing-slash variants
in the implementation fixtures as well as the relative case.

Return one mutable ledger with success, total=10, completed, steps, failed and
documented inert describe(). steps contains only attempted original records with
source/argv/cwd/result/failure. failed aliases its actual record. Native process
result/failure/code/signal/partial fields remain original. completed counts
successful file checks. No reusable-function host summary is emitted.

### test

Construct the cases once from this VM's actual source module and call the
existing tools.check. Return exactly that original TR2 workspace. Its stats(),
describe() and output() read original builder/child/function/chunk values.
Expected false assertions return failure data and still complete the explicit
cases. Its success predicate is workspace.stats().success. There is no new scalar
workspace.success field or flattened test-result copy.

### build

Use the declared output directory ROOT/target/textstats. First reuse
prepare.directories with the two parent-side paths
ROOT/target/textstats/report and ROOT/target/textstats/notices. Its existing
parents=true behavior prepares their common parent as needed,
retaining the actual preparation workspace. Then issue these three commands in
order with cwd=ROOT, inherited stdout/stderr and EOF stdin.

| Source | Named output |
| --- | --- |
| src/main.fnl | target/textstats/main.lua |
| src/textstats.fnl | target/textstats/textstats.lua |
| src/report/summary.fnl | target/textstats/report/summary.lua |

Each argv is [FINO, "--compile", "--output", OUTPUT, "--", SOURCE]. Compiler
output validation and per-file commit semantics remain host-owned. A separate
preflight --check inside build would repeat macro effects, so build compiles each
file once. verify's earlier check is an explicitly separate selected workflow.

Finally copy exactly five declared files with standard binary Lua I/O, ROOT's
NOTICE.md and its four notices/*-LICENSE files into target/textstats/notices/.
Retain paths and actual native messages/codes for returned read/write/close
failures. Always attempt to close opened handles. Unexpected thrown objects and
native interruption stay original, with a primary thrown error taking precedence
over close errors. Earlier files and partial owned outputs remain after failure.
The named copies use rb/wb and truncate an existing declared destination, retaining
the native filesystem's symlink/permissions behavior. This is a per-file copy
with possible partial bytes, and no atomic replacement or tree transaction.
No rollback or directory scan is part of this fixed-file operation.

Return one mutable ledger with success, total=9, completed, steps, failed and
inert describe(). Its operations are one preparation, three compiles, five
copies. Preparation retains its original workspace, compile records retain
original native result/failure objects, and copy records retain true or a plain
operation/path/message/code failure plus any secondary close failure. failed
aliases the actual attempted record. Counts describe this ledger. describe reads
current retained fields and performs no I/O. Builds write their declared artifact
paths, retaining prior effects and ordinary per-file replacement behavior.
Each record has a prepare/compile/copy kind. Preparation stores its workspace,
compile stores argv/cwd/source/output/result/failure, and copy stores
source/output/result/failure. These describe completed/attempted ordinary calls.

The runtime artifact has main.lua, textstats.lua, report/summary.lua and the five
notice files. The selected runtime counting path uses those three Lua files.
The source project retains its complete optional test-engine evidence tree.
TR3-D verifies this counting path in ordinary Lua using only standard libraries
and the three explicit Lua files. The optional source test/project APIs retain
their declared host/dependency requirements. Plain Lua
receives an explicit search template through a simple
lookup path when the real artifact directory contains Lua template characters.
Source config and compiled-runtime delivery remain separate documented boundaries.

### verify and task presentation

The selected ordinary API summary reads `Verified N of 3 workflow(s) for ROOT
ROOT_VALUE with current-vm tests.` Failure reads `Verification stopped at NAME
for ROOT ROOT_VALUE with current-vm tests (N of 3 workflow(s) completed).` followed
by the original failed workspace's description. ROOT and test-scope are read
from the mutable aggregate. Counts record successful workflows. This text
retains both filesystem and owning-VM scopes before any failure detail.

Call the ordinary lexical check -> test -> build functions in order. Return one
aggregate with success, total=3, completed, workspaces, failed, failed-name, fino,
root, test-scope="current-vm", test-function and inert describe(). test-function
is the original lexical test function used by composition. workspaces retains
ordered attempted original values. failed
aliases the first failing workflow workspace. Test success is read through stats.
completed counts successful workflows, with no invented test/assertion totals.
Expected test failure retains the original test workspace and skips build.

Task run-check/run-build/run-verify call their data function once, raise a normal
failure description on unsuccessful results, or check one stdout summary write
and flush and return the same successful value. run-test reuses tools.run with
the same ordinary case factory, executing cases once. Composed data workflows
use quiet test/check/build functions, with no per-workflow summary wrappers.
Child-owned output and earlier effects remain. Ordinary task failures are status
1, with native child code/signal inspectable in retained data. Actual runtime
Interrupted follows status 130. Failed task -i retains the existing entry policy.
An ordinary child nonzero exit or signal is a failed native result retained in
its ledger, giving the wrapper's normal failure status. A parent Runtime
cancellation instead raises Interrupted through process.run after its existing
child cleanup/reaping. Keep that distinction and the original native fields.

## Bounded implementation and acceptance sequence

1. TR3-B implements the source tool, documented live row helper, ordinary test
   factory and explicit fresh-copy dependency recipe. Verify pure functions,
   caller-relative source execution, errors and dependency bytes before adding
   the host workflow.
2. TR3-C implements project setup and check, then test/build/verify in reviewable
   slices. Validate missing-dependency/tool queries, defaults/overrides, literal
   argv/cwd/EOF, fail-fast aliases/partial effects and actual native cancellation.
3. TR3-D verifies a copied starter plus copied Fino outside the checkout, real
   failed/corrected tests, direct and public embedding/live -i inspection,
   completion/help/source and full explicit compiled runtime/notice delivery.
   Remove only temporary source copies. Verify normal module cache ownership
   and the two-tree ROOT distinction. Run the fresh full ROADMAP gate plus new
   applicable suites before TR3 acceptance, then stop for human scope selection.

Every chunk uses local implementation, focused checks, Claude kit review and the
normal branch/commit/merge/push cycle. TR1/TR2 and the prior audit are inherited
foundations. TR3-B verifies the source/preparation slice. Project/workflow and
full delivery acceptance follow in TR3-C/D.

TR3-C1 implemented run/check registration. The reusable check returns the
ledger described above and its success presentation is `Checked 10 of 10 file(s).`
Both task closures validate selected arguments before optional module imports.
The config captures `/` for `/fino.fnl` and preserves literal backslashes in the
canonical parent. TR3-C2 adds test, while build/verify remain later slices. The README
preparation recipe copies the eight declared starter-owned files explicitly.

TR3-C2's ordinary test and run-test validate exact zero arity before optional
imports. Both construct cases once with the owning VM's current textstats.count
and textstats_tests.cases. test tail-delegates tools.check and returns its exact
quiet live workspace. run-test tail-delegates tools.run, preserving its checked
summary/status policy and original success return. The task closure validates
before importing project_tasks. Existing run/check functions and defaults remain
byte-identical. New tests prove real failed/corrected assertions, captured output,
original aliases, independent builders, cached source functions, prior effects
and unexpected/typed interruption identity. Full milestone acceptance follows
build/verify and complete delivery.

TR3-C3A implements the ordinary nine-operation build/run-build APIs. The config
registered run/check/test in that slice. The reusable build's success description is
`Built 9 of 9 operation(s).` Copy failure.close-failure stores a secondary expected
close record with operation/path/message/code. The source closes before opening
the destination, and both method lookup and calls stay inside protected cleanup
boundaries. Copies read these declared notice files wholly into memory. Existing
function definitions, staging filenames and frozen dependencies remain unchanged.
Build-task integration and full artifact delivery receive their own fixtures.

TR3-C3B adds a documented ordinary build closure, tail-delegating run-build after
the existing arguments helper selects and validates zero/one/two FINO/ROOT
values. All prior config/default/task definitions and the full ordinary workflow
module remain byte-identical. Metadata states child ROOT/PATH resolution and
absolute-tool copy reproducibility. Its shared complete build corpus runs through
both the direct presentation function and the task entry. Lazy queries, defaults,
symlink capture, raw arity, original live ledger/native aliases and parent typed
interruption/recovery retain their existing ownership. Verify and complete
artifact acceptance remain later selected increments.

TR3-C4A implements ordinary verify/run-verify with the scope-aware summary above.
The aggregate records its literal fino/root and original lexical test-function,
and retains original check/test/build workspaces. Its helpers read the mutable
counts, root and test-scope fields. A two-tree fixture keeps code/tests owned by
A while checking/compiling target B, whose runtime body intentionally differs.
At C4A the CLI registry stayed run/check/test/build pending task registration.


TR3-C4B registers the ordinary verify closure through the unchanged arguments
helper and run-verify presentation. Zero/one/two literal FINO/ROOT overrides
validate before imports. Its descriptor and function help identify filesystem
check/build ROOT and current-VM source/functions/caches, including ROOT overrides,
plus child ROOT/PATH tool resolution and absolute executable reproducibility.
All prior config definitions, the full ordinary workflow module and frozen
preparation inputs remain unchanged. Complete delivery and milestone acceptance
follow in TR3-D.


## TR3-D delivery boundary

The prepared source project is the complete copyable task-runner example. Its
26 explicitly supplied files retain the eight starter-owned inputs, four
ordinary library inputs, ten-file Test.Builder original/derived/license/docs/
manifest/patch tree and four source-library notices. It requires a Fino host for
project/process/filesystem workflows. The Fennel config stays executable source.

The independent command runtime is exactly main.lua, textstats.lua,
report/summary.lua and notices/{NOTICE.md,FENNEL-LICENSE,ARGPARSE-LICENSE,
LUNAJSON-LICENSE,TINYTOML-LICENSE}. The README's fresh-destination deployment
block copies these existing build outputs explicitly, after checking all eight
inputs before creating the destination. It retains partial copy effects. No
additional compiler/engine/module bundling occurs. Standard Lua runs its counting
path using an explicit package.path. Only the count/read/run command path is
claimed by this artifact. Optional JSON formatting in the reused report module
retains its separate optional dependency.

Delivery fixtures retain a complete separately relocated source-project copy
with frozen dependency/evidence bytes. They relocate the independent runtime,
remove only the temporary application source path that built it and exclude
the source-project archive from all runtime lookup. Only the runtime's eight
files are visible through its explicit module template. A simple lookup symlink
supplies ordinary Lua templates when the real path contains semicolons/question
marks. A copied public embedding host and Fino keep actual returned rows/helpers.
Emitted Lua uses ordinary function metadata. h reports an undocumented function,
and s displays the retained Lua snapshot in Fino. Source-project Fennel functions
keep their authored metadata. Returned rows and callable values remain live.

Neither deliverable settles complete binary distribution licensing, platform
support or the project's unselected license. The source/command/notices evidence
remains local macOS arm64/Unix. Final acceptance requires the new delivery suite
and a fresh full current gate plus provenance reconstruction.
