# textstats source starter

This slice supplies ordinary source functions, seven test cases, project run/check/test/build/verify
tasks and explicit fresh-copy preparation. Ordinary serial verification is available.
The complete source-project and independent command-runtime recipes are below.
The TR3 contract is recorded in the Fino checkout's docs/starter.md.

## Prepare a local copy

From the Fino checkout, choose a fresh destination whose parent exists.

```sh
FINO_SOURCE="$PWD"
FINO_STARTER_OUT="$FINO_SOURCE/target/textstats-source-demo"
FINO_BINARY="$FINO_SOURCE/target/debug/fino"
```

Preparation requires a Unix shell, cp/mkdir/dirname and the shasum executable
with SHA-256 check support. Current execution evidence is macOS. The staging
subshell checks frozen dependency bytes with the local shasum tool
before creating the destination. It copies explicit source libraries and the
complete selected Test.Builder source/notice/patch tree. Existing destinations
and symlinks reject before copying. Partial preparation leaves its files for
inspection, and another preparation uses a fresh destination.

<!-- fino-starter:stage -->
```sh
(
set -eu
test ! -e "$FINO_STARTER_OUT"
test ! -L "$FINO_STARTER_OUT"
(cd "$FINO_SOURCE" && shasum -a 256 -c examples/starter/dependencies.sha256)
mkdir "$FINO_STARTER_OUT"
for file in README.md NOTICE.md dependencies.sha256 src/main.fnl src/textstats.fnl tests/textstats_tests.fnl fino.fnl tasks/project_tasks.fnl; do
  mkdir -p "$FINO_STARTER_OUT/$(dirname "$file")"
  cp "$FINO_SOURCE/examples/starter/$file" "$FINO_STARTER_OUT/$file"
done
mkdir -p "$FINO_STARTER_OUT/src/report" "$FINO_STARTER_OUT/lib/testing" \
  "$FINO_STARTER_OUT/lib/automation" "$FINO_STARTER_OUT/vendor" "$FINO_STARTER_OUT/notices"
cp "$FINO_SOURCE/examples/report/summary.fnl" "$FINO_STARTER_OUT/src/report/summary.fnl"
cp "$FINO_SOURCE/examples/testing/test_tools.fnl" "$FINO_STARTER_OUT/lib/testing/test_tools.fnl"
cp "$FINO_SOURCE/examples/testing/summary_tests.fnl" "$FINO_STARTER_OUT/lib/testing/summary_tests.fnl"
cp "$FINO_SOURCE/examples/project/src/prepare.fnl" "$FINO_STARTER_OUT/lib/automation/prepare.fnl"
for file in COPYRIGHT README.md CHANGES manifest.json src/Test/Builder.lua docs/testbuilder.md \
  rockspec/lua-testmore-0.3.7-1.rockspec compat/manifest.json compat/host-streams.patch compat/Test/Builder.lua; do
  mkdir -p "$FINO_STARTER_OUT/vendor/testmore/$(dirname "$file")"
  cp "$FINO_SOURCE/vendor/testmore/$file" "$FINO_STARTER_OUT/vendor/testmore/$file"
done
cp "$FINO_SOURCE/vendor/FENNEL-LICENSE" "$FINO_STARTER_OUT/notices/FENNEL-LICENSE"
cp "$FINO_SOURCE/vendor/argparse/LICENSE" "$FINO_STARTER_OUT/notices/ARGPARSE-LICENSE"
cp "$FINO_SOURCE/vendor/lunajson/LICENSE" "$FINO_STARTER_OUT/notices/LUNAJSON-LICENSE"
cp "$FINO_SOURCE/vendor/tinytoml/LICENSE" "$FINO_STARTER_OUT/notices/TINYTOML-LICENSE"
)
```

Source provenance and licensing limits are recorded in [NOTICE.md](NOTICE.md).
Preparation uses local files and ordinary shell copying. It performs no downloads.
The retained dependencies.sha256 names files in the supplying Fino checkout.
Run its verification there as the recipe does. Prepared paths are mapped by the
explicit copy commands. The recipe copies only the declared files, including the
complete selected ten-file Test.Builder tree.

## Run the source command

Use the prepared absolute paths from another directory with a caller data file.

```sh
printf 'one two\n' > notes.txt
"$FINO_BINARY" "$FINO_STARTER_OUT/src/main.fnl" notes.txt
"$FINO_BINARY" --no-init --no-history -i "$FINO_STARTER_OUT/src/main.fnl" notes.txt
```

The command prints `notes.txt: 8 bytes, 1 lines, 2 words.` and returns the original
editable row. Source scripts find sibling modules, while data paths use caller
cwd. FILE is exactly one literal argument, including an option-shaped filename.
The reader loads the entire file into memory for this small tool.

At the REPL, the original return is available as workspace.

```fennel
(= workspace (. script-results 1))
(set workspace.words 7)
(workspace.describe)
```

## Ordinary functions and cases

The textstats module exports count(TEXT, LABEL), read(FILE) and run(FILE), with
strict arity and nonempty UTF-8 labels/paths without NUL. count/read return the
actual report.summary row with a describe helper reading its live fields. run
adds checked output and flush. Missing or retyped numeric fields raise ordinary
formatting errors when described. Unexpected errors and interruption propagate.

The textstats_tests module exports cases(count), accepting the actual count
function. Construction runs no cases. It reuses the five summary cases and adds
live-description and binary/literal-label cases. The qualified test_tools.check
returns the original live test workspace with expected assertion failures as
data. test_tools.run adds checked summary/status ownership.

For direct calls in a configured host, import textstats from src, textstats_tests
from tests and testing.test_tools from lib. The engine root is
vendor/testmore/compat. Ordinary require/cache/preload behavior stays host-owned.
The source and test factories are inert on import, and optional libraries load
inside calls. Source config and compiled-runtime delivery remain separate.

## Project run, check, test, build and verify tasks

The prepared fino.fnl declares src/tests/tasks/lib and the supplied test engine
roots. Its setup captures the canonical config parent and literal tool name fino.
Setup constructs ordinary tables/functions. It does not import task modules,
probe tools or run task bodies. General executable Fennel setup retains its
normal trusted-code effect policy. Help/listing work before preparation too.

```sh
"$FINO_BINARY" --project "$FINO_STARTER_OUT" --tasks
"$FINO_BINARY" --project "$FINO_STARTER_OUT" --task-help check
"$FINO_BINARY" --project "$FINO_STARTER_OUT" --task run notes.txt
"$FINO_BINARY" --project "$FINO_STARTER_OUT" --task check "$FINO_BINARY"
"$FINO_BINARY" --project "$FINO_STARTER_OUT" --task test
"$FINO_BINARY" --project "$FINO_STARTER_OUT" --task-help build
```

run takes exactly one literal FILE, using caller cwd, and returns the same live
row as the source function. check accepts zero arguments for fino/config-root
defaults, one FINO override, or FINO ROOT. ROOT requires FINO. Selected values
must be nonempty UTF-8 strings without NUL and validate before optional imports.
Relative ROOT uses caller cwd. FINO containing a separator resolves against child
ROOT, and bare names use child PATH. Use an absolute executable for reproducible
copies. An operand --help stays literal after --task.

The ordinary project_tasks.check(FINO, ROOT) checks ten explicitly listed source
files with literal argv [FINO, "--check", "--", SOURCE], child cwd ROOT, inherited
stdout/stderr and EOF stdin. It skips runtime bodies, while compile-time macros
may run. It does not recursively check require targets. It returns one quiet
mutable ledger with success, total=10, completed, steps, failed and describe().
Only attempted records appear. Each retains source/argv/cwd and the original
native result/failure objects. failed aliases the failed record, and completed
counts successful file checks. describe reads current fields without I/O.

run-check adds one checked summary write/flush, returns the original successful
ledger or raises on a failed check. The task's normal failure status is 1, with
native child code/signal retained in the data function's ledger. Parent Runtime
interruption follows status 130, stops later commands and preserves prior effects.
Unexpected errors propagate. A thrown error returns no ledger or retrieval handle.
Successful -i retains the original return as workspace and script-results[1].

test takes exactly zero arguments and uses this VM's selected source/test
functions and normal module caches. It loads optional libraries only in the
body, constructs the seven ordinary cases once and delegates Test.Builder
accounting/output to the existing testing.test_tools caller.

The ordinary project_tasks.test() returns the exact quiet live test workspace.
Expected assertion failures stay data, so the calling script can still exit 0.
Read passing state through workspace.stats().success. Cases retain
the original definition/run/data values, and builder/chunks/stats/describe/output
remain editable live values. Independent calls create independent builders while
normal module caches remain shared. Helpers inspect current data without reruns.

project_tasks.run-test() and the test task delegate the existing tools.run once.
Success prints `Checked 7 of 7 case(s), 0 failed, 12 assertion(s).` with checked
write/flush and returns the same original workspace. Expected test failures raise
before summary output and exit 1. Unexpected errors and native interruption keep
their identity and earlier effects, stop later cases, and return no workspace.
Parent Runtime cancellation uses status 130 and permits a fresh later call.
Successful -i preserves the actual workspace and its functions for inspection.
An extra operand such as --help is a literal task argument and fails arity before
optional imports. The independent compiled command is staged below.

## Ordinary build functions

project_tasks.build(FINO, ROOT) and run-build(FINO, ROOT) are available through
require, scripts and the REPL. Both validate exactly two nonempty UTF-8 strings
without NUL before optional imports or effects. The lazy build task uses the
same zero/one/two FINO/ROOT defaults as check. Use an absolute FINO for
reproducible copies. Tool paths containing separators resolve against child ROOT,
and bare names use child PATH. Task setup/help/listing constructs metadata before
optional task/preparation/process/engine imports or tool lookup.

<!-- fino-starter:build-task -->
```sh
"$FINO_BINARY" --project "$FINO_STARTER_OUT" --task build \
  "$FINO_BINARY" "$FINO_STARTER_OUT"
```

Zero arguments use literal fino and the captured canonical config parent. One
FINO overrides the tool, while FINO ROOT overrides both. Selected values validate
before imports. Task-time argv stays separate from setup context. The task
tail-delegates run-build and returns its actual successful live ledger after one
checked summary, or raises on failure. -i retains that original value for
inspection. Relative ROOT uses caller cwd and module caches belong to the owning VM.

The data/presentation functions are also ordinary callable module exports.

<!-- fino-starter:build -->
```sh
"$FINO_BINARY" --project "$FINO_STARTER_OUT" -e \
  '(local p (require :project_tasks)) (p.run-build (. arg 1) (. arg 2))' \
  "$FINO_BINARY" "$FINO_STARTER_OUT"
```

build returns a quiet mutable ledger with success, total=9, completed, steps,
failed and an inert live describe(). Its nine operations are one existing
automation.prepare.directories call for the report/notices parents, three Fino
compiler calls, and five fixed notice copies. The compiler receives ROOT-relative
source/output argv with child cwd ROOT, inherited streams and EOF stdin.
Parent file/directory paths join literal ROOT once. Relative ROOT uses caller
cwd, `/` keeps one leading slash, and trailing slashes remain literal.

The target/textstats directory receives main.lua, textstats.lua and
report/summary.lua. Its notices directory receives NOTICE.md plus the four
supplied source-library licenses. Compilation emits ordinary Lua with explicit
dependencies. The runtime deployment section verifies relocated ordinary-Lua
execution. The source project retains its selected optional test-engine evidence.

Each attempted prepare/compile/copy record is retained. Preparation keeps its
original workspace. Compiles keep argv/cwd/source/output and original native
result/failure tables. Copies keep literal source/output and true or a failure
with operation/path/message/code. A secondary expected close failure is stored
as failure.close-failure. failed aliases its actual record. completed counts
successful operations, with preparation counting once for its two directories.

Fixed copies read whole files in binary mode and close the source before opening
the destination in wb mode. Every opened handle gets a close attempt. Primary
thrown errors outrank close errors, while an unexpected close error propagates
ahead of an expected returned I/O failure. Expected read/write failures retain
secondary expected close data. Prior files, truncated destinations and partial
bytes remain after failure, following native filesystem/symlink behavior.

run-build calls build once, raises on expected failure or checks one summary
write/flush and returns the original successful ledger. Its success summary is
`Built 9 of 9 operation(s).` Child code/signal remain inspectable through the
data function. Unexpected errors and Runtime interruption propagate with earlier
effects retained. Normal wrapper failure exits 1 and parent cancellation exits
130. Helpers read current retained fields, and successful -i keeps the live value.

## Serial verification

project_tasks.verify(FINO, ROOT) validates exactly two nonempty UTF-8 strings
without NUL before effects,
then calls the original lexical check, test and build functions in order. Each
is the quiet data function, with child-owned output passing through normally.
run-verify adds one checked summary and returns the original successful aggregate,
or raises on failure. The lazy verify task delegates this same function.

<!-- fino-starter:verify -->
```sh
"$FINO_BINARY" --project "$FINO_STARTER_OUT" -e \
  '(local p (require :project_tasks)) (p.run-verify (. arg 1) (. arg 2))' \
  "$FINO_BINARY" "$FINO_STARTER_OUT"
```

The mutable aggregate has success, total=3, completed, workspaces, failed,
failed-name, fino, root, test-scope="current-vm", test-function and describe().
Its ordered workspaces retain the actual check ledger, test workspace and build
ledger. failed aliases the first unsuccessful workspace and failed-name records
check/test/build. completed counts successful workflows. Test success is read
through stats().success, retaining original cases, builders, functions and chunks.
test-function is the original lexical function used by this composition.

ROOT selects the filesystem checks and build outputs. Tests use the owning VM's
selected module roots, source functions and normal caches. An override remains
an explicit filesystem target, with current-VM tests identified in both success
and failure descriptions. Selecting another tree's test code requires its config
and appropriate owning runtime. The aggregate stores the literal provided FINO
and ROOT values, and describe reads current mutable counts and scope fields.

Success reads `Verified 3 of 3 workflow(s) for ROOT ROOT_VALUE with current-vm tests.`
Failure identifies the workflow, command ROOT, current-VM tests and the original
failure description. Expected operational or assertion failures return data in
verify, stopping later workflows while retaining earlier original results/effects.
run-verify raises expected failures/status1 before summary output. Unexpected
errors and parent Runtime interruption propagate unchanged with earlier effects
retained. Parent cancellation uses status130. A thrown error returns no aggregate.
Successful -i retains the original value and live helpers for inspection. The
runtime deployment section covers the separate source-free counting command.


The verify task uses zero/one/two literal overrides through the same arguments
helper as check/build. Zero selects literal fino and the canonical config parent.
One overrides FINO, and FINO ROOT overrides both. It validates selected strings
before importing project_tasks, then tail-delegates run-verify and returns the
original successful aggregate after one checked scope-aware summary. Help/listing
works with task/source/engine/preparation libraries and tools unavailable.

<!-- fino-starter:verify-task -->
```sh
"$FINO_BINARY" --project "$FINO_STARTER_OUT" --task verify \
  "$FINO_BINARY" "$FINO_STARTER_OUT"
```

ROOT overrides select filesystem check/build targets. Tests retain the owning
VM's source functions and caches, as help and every success/failure description
state. Relative ROOT uses caller cwd. Tool paths containing separators resolve
against child ROOT, bare names use child PATH, and an absolute FINO makes copied
execution reproducible. Literal --help after --task is a FINO operand. The
registry is exactly run/check/test/build/verify. The deployment section defines
the independent runtime artifact and its separate source-project evidence.


## Deploy the compiled command

The prepared source project contains all 26 declared files for source tasks,
tests, optional Test.Builder and provenance. Keep that complete project when
using check/test/build/verify. Project/process/filesystem workflows use Fino, and
fino.fnl stays executable source.

The independent command runtime uses the three Lua files and five notices
already produced by build or verify. First set FINO_STARTER_RUNTIME_OUT to a
fresh absolute destination with an existing parent. FINO_STARTER_OUT remains the
prepared source project from the setup section. Then run this block. All eight inputs are checked before the
destination is created. A later copy failure retains earlier files.

<!-- fino-starter:runtime-stage -->
```sh
(
set -eu
test ! -e "$FINO_STARTER_RUNTIME_OUT"
test ! -L "$FINO_STARTER_RUNTIME_OUT"
for file in main.lua textstats.lua report/summary.lua notices/NOTICE.md \
  notices/FENNEL-LICENSE notices/ARGPARSE-LICENSE notices/LUNAJSON-LICENSE notices/TINYTOML-LICENSE; do
  test -f "$FINO_STARTER_OUT/target/textstats/$file"
done
mkdir "$FINO_STARTER_RUNTIME_OUT"
mkdir "$FINO_STARTER_RUNTIME_OUT/report" "$FINO_STARTER_RUNTIME_OUT/notices"
for file in main.lua textstats.lua report/summary.lua notices/NOTICE.md \
  notices/FENNEL-LICENSE notices/ARGPARSE-LICENSE notices/LUNAJSON-LICENSE notices/TINYTOML-LICENSE; do
  cp "$FINO_STARTER_OUT/target/textstats/$file" "$FINO_STARTER_RUNTIME_OUT/$file"
done
)
```

Relocate that complete runtime directory freely. Its counting path uses only
ordinary Lua and these explicit modules. The optional JSON formatter in the
reused report library keeps its separate dependency. The test engine and
project workflows stay with the complete source project. The runtime notices
retain provenance and source-library licenses. Complete binary distribution
licensing and Fino's project license remain separate release decisions.

Set FINO_RUNTIME_MODULES to an absolute module lookup directory. Lua interprets
semicolons and question marks in package.path as template syntax. When the real
runtime path contains those characters, create a symlink with a simple path and
use it for FINO_RUNTIME_MODULES. Caller data paths keep caller cwd. With an
absolute LUA_BINARY and FINO_BINARY, run the deployed command from another cwd.
Set LUA_BINARY to your ordinary Lua executable and retain FINO_BINARY from the
setup section. Set FINO_STARTER_RUNTIME_OUT to the relocated runtime directory
and FINO_RUNTIME_MODULES to its simple lookup path. Create notes.txt in the
calling directory with printf 'one two\n' as in the source-command section.

<!-- fino-starter:runtime-run -->
```sh
(
set -eu
unset LUA_INIT LUA_INIT_5_4 LUA_INIT_5_5
export LUA_PATH="$FINO_RUNTIME_MODULES/?.lua"
export LUA_PATH_5_4="$LUA_PATH" LUA_PATH_5_5="$LUA_PATH"
export LUA_CPATH="" LUA_CPATH_5_4="" LUA_CPATH_5_5=""
"$LUA_BINARY" "$FINO_STARTER_RUNTIME_OUT/main.lua" notes.txt
"$FINO_BINARY" --no-init --no-history "$FINO_STARTER_RUNTIME_OUT/main.lua" notes.txt
)
```

Both print `notes.txt: 8 bytes, 1 lines, 2 words.` for the source example's
notes.txt. Fino -i and public embedding retain the actual row and live describe
helper. Emitted Lua has ordinary function metadata. h shows an undocumented
function, and s displays retained Lua source in Fino. The source project keeps
its authored Fennel help metadata. The source
project's complete dependency hashes/engine/notices evidence travels with that
separate source copy, with source-supply paths retained in dependencies.sha256.
