# Ordinary Fennel test functions

This source slice uses the qualified Test.Builder engine for five real tests of
report.summary.count. Task registration and a status-owning presentation wrapper
follow in the next slice. The current script returns assertion failures as live
data with process status 0. Unexpected errors raise through the runtime normally.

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

workspace.builder is the original root. workspace.cases contains original run
functions/definition references and actual child data. workspace.chunks is the
editable captured output. stats(), describe() and output() read current values
without rerunning tests. stats returns a fresh summary, while the engine and
case data retain their live identities. Each check uses a fresh root.

The engine pin, two-line host-stream patch, notices and ownership limits are
documented in the [testing contract](../../docs/testing.md). The complete
dependency/evidence tree is under [vendor/testmore](../../vendor/testmore/manifest.json).
