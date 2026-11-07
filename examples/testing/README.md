# Ordinary Fennel test tasks

The static project runs five real tests of report.summary.count using the
qualified Test.Builder engine. From the Fino checkout

```sh
target/debug/fino --project examples/testing --tasks
target/debug/fino --project examples/testing --task-help test
target/debug/fino --project examples/testing --task test
```

Success prints one checked summary line and returns the original live workspace.
Failed tests exit 1. A write/flush failure also exits 1, including a closed reader.
Native interruption follows the runtime's status-130 policy. Earlier effects and
partial output remain available to their owners. Static help/listing reads only
manifest metadata and works with task modules/dependencies absent.

Inspect the successful task result interactively

```sh
target/debug/fino --no-init --project examples/testing -i --task test
```

The REPL's workspace is that original returned value. For example

```fennel
(workspace.stats)
(workspace.describe)
(workspace.output)
```

The manifest's literal paths select the examples source root and pinned optional
engine relative to the resolved manifest directory. Absolute --project paths
work from another cwd. Data paths in ordinary cases stay caller-relative.

## Executable Fennel project

A separate opt-in config delegates to the same ordinary testing.tasks.test
function. Select it explicitly from the checkout

```sh
target/debug/fino --project examples/testing/fennel --tasks
target/debug/fino --project examples/testing/fennel --task-help test
target/debug/fino --project examples/testing/fennel --task test
target/debug/fino --no-init --project examples/testing/fennel -i --task test
```

It accepts zero task arguments and returns the original successful workspace
with the same checked output and status-1/130 policy. Config setup defines only
tables/functions. Listing/help evaluates this trusted Fennel setup without
importing task modules, initializing the optional engine or running cases.
Executable configs retain the general policy that author-written setup can have
effects. Static TOML queries keep their no-VM behavior.

The nested directory avoids a same-directory format ambiguity. Its literal paths
select the same examples source root and pinned engine relative to the resolved
config. An absolute --project selection works from another cwd, with caller data
paths unchanged. Passing --help after --task is a literal task argument and fails
zero-argument validation before optional imports.

The Fennel project file remains source configuration. Compiled ordinary modules
can be delivered through the static project or direct Lua calls, as shown below.

## Data-returning scripts and functions

The quiet data script returns assertion failures as live data with process
status 0. Unexpected errors raise through the runtime normally.

From the Fino checkout, explicitly make the pinned optional engine available

```sh
LUA_PATH="$PWD/vendor/testmore/compat/?.lua;;" \
  target/debug/fino examples/test-summary.fnl
```

The script returns one quiet workspace. Its source-relative modules live under
examples, and the optional Test.Builder uses ordinary Lua module lookup. Supply
absolute script/engine paths when invoking from another cwd. Data paths in test
functions remain caller-relative. The library preserves path/cache configuration.

A script beside test-summary.fnl can inspect the result with ordinary code

```fennel
(local tools (require :testing.test_tools))
(local suite (require :testing.summary_tests))
(local summary (require :report.summary))
(local workspace (tools.check (suite.cases summary.count)))
(print (workspace.describe))
workspace
```

Passing output is

```text
Checked 5 of 5 case(s), 0 failed, 8 assertion(s).
```

Construct a case list directly when building your own tools

```fennel
(tools.check
  [{:name :addition
    :run (fn [test] (test:ok (= (+ 1 1) 2) "addition"))}])
```

check validates the entire plain list before loading the optional engine or
running cases. Each run is an ordinary function receiving the actual builder.
Expected false assertions become result data. Unexpected errors stop later
cases and propagate with their original identity.

tools.run(cases) adds checked task presentation and returns that same successful
workspace. testing.tasks.test() is an ordinary zero-argument function, with
optional imports inside its body. Project registration points at this function.

workspace.builder is the original root. workspace.cases contains original run
functions/definition references and actual child data. workspace.chunks is the
editable captured output. stats(), describe() and output() read current values
without rerunning tests. stats returns a fresh summary, while the engine and
case data retain their live identities. Each check uses a fresh root.

The engine pin, two-line host-stream patch, notices and ownership limits are
documented in the [testing contract](../../docs/testing.md). The complete
dependency/evidence tree is under [vendor/testmore](../../vendor/testmore/manifest.json).

## Explicit compiled delivery

From the checkout, choose a fresh local destination and an already-built Fino.

```sh
FINO_SOURCE="$PWD"
FINO_BINARY="$FINO_SOURCE/target/debug/fino"
FINO_TESTING_OUT="$FINO_SOURCE/target/testing-lua-demo"
```

Stage the five compiled application files, unchanged static manifest, complete
optional engine/evidence tree and notices for Fino's four vendored Lua/Fennel
sources. The staging subshell stops on failure.
An interrupted preparation leaves its partial files for inspection. Choose a
fresh destination before another preparation.

<!-- fino-testing:stage -->
```sh
(
set -eu
test -x "$FINO_BINARY"
test ! -e "$FINO_TESTING_OUT"
test ! -L "$FINO_TESTING_OUT"
mkdir -p "$FINO_TESTING_OUT/examples/testing" "$FINO_TESTING_OUT/examples/report" \
  "$FINO_TESTING_OUT/vendor" "$FINO_TESTING_OUT/notices"
cp "$FINO_SOURCE/examples/testing/fino.toml" "$FINO_TESTING_OUT/examples/testing/fino.toml"
cp -R "$FINO_SOURCE/vendor/testmore" "$FINO_TESTING_OUT/vendor/testmore"
cp "$FINO_SOURCE/vendor/FENNEL-LICENSE" "$FINO_TESTING_OUT/notices/FENNEL-LICENSE"
cp "$FINO_SOURCE/vendor/argparse/LICENSE" "$FINO_TESTING_OUT/notices/ARGPARSE-LICENSE"
cp "$FINO_SOURCE/vendor/lunajson/LICENSE" "$FINO_TESTING_OUT/notices/LUNAJSON-LICENSE"
cp "$FINO_SOURCE/vendor/tinytoml/LICENSE" "$FINO_TESTING_OUT/notices/TINYTOML-LICENSE"
for module in test-summary testing/test_tools testing/summary_tests testing/tasks report/summary; do
  "$FINO_BINARY" --compile -o "$FINO_TESTING_OUT/examples/$module.lua" \
    "$FINO_SOURCE/examples/$module.fnl"
done
)
```

The artifact contains ordinary Lua source. Its module names and the manifest's
literal relative roots survive relocation. Run the task from any cwd with an
absolute artifact path.

```sh
"$FINO_BINARY" --project "$FINO_TESTING_OUT/examples/testing" --task test
```

For an installed ordinary Lua host, supply the two explicit search templates.

```sh
LUA_PATH="$FINO_TESTING_OUT/examples/?.lua;$FINO_TESTING_OUT/vendor/testmore/compat/?.lua" \
  lua "$FINO_TESTING_OUT/examples/test-summary.lua"
```

That script is quiet and returns expected assertion failures as data. Ordinary
Lua code can call `require("testing.tasks").test()` for checked task presentation
and failure status 1. Lua interprets `;` and `?` in search templates. Use a simple
directory symlink for lookup when the real artifact name contains those characters.
Relative data files still use caller cwd. Fino supplies its own REPL/runtime
services, and plain Lua owns its signals and process policy. Emitted Lua retains
its normal Lua diagnostic locations and metadata behavior.

The [delivery fixture](../../tests/testing_delivery_pty.py) executes the exact stage
block above, removes only its temporary application source copy, relocates the
artifact and runs both hosts with ambient/native paths excluded. It checks actual
failure/correction, editable original workspace/helper values and errors, complete
engine/notices/patch bytes and copied-Fino SIGINT recovery. This is local delivery
evidence. Project licensing, distribution and additional platforms remain separate
release decisions.
