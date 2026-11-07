# Fino

A Fennel task runner with an interactive development environment, powered by Lua.

Write tasks as ordinary functions. Compose them with normal calls, reuse Lua
libraries, and keep their returned values open in the REPL to inspect and debug.
Fino also runs Fennel/Lua scripts and embeds in Rust applications.

**Status:** unreleased development software. Build from source today; packaged
releases and a supported-platform matrix are not available yet. Current terminal
and process verification is on macOS arm64/Unix. Interfaces may change before a
first release. See the [roadmap](ROADMAP.md) for the selected next work.

## Build from source

From a checkout, with a recent Rust toolchain (edition 2024) and native C build
tools for vendored Lua:

```sh
cargo build --locked --release --bin fino
./target/release/fino --help
./target/release/fino --version
export PATH="$PWD/target/release:$PATH"
fino -e '(print (+ 20 22))'
# 42
```

Cargo may fetch the locked dependencies on a first build. Add `--offline` when
they are already cached. The PATH change above is local to your shell.
Running Fino needs no separate Lua or Fennel installation: Fennel 1.6.1, Lua 5.4
and the interpreter support modules are embedded. `fino --version` prints the
built package version. Application code and data live in ordinary files.
See [local builds and copies](docs/local-running.md) for details.

## Your first project task

Create these two files in a new project directory.

`fino.fnl` describes the task; the optional module loads only when it runs:

<!-- fino-readme:project -->
```fennel
{:version 1
 :paths ["src"]
 :tasks {:hello {:description "Greet NAME and return an editable workspace."
                 :args ["NAME"]
                 :run (fn [...]
                        (local workspace ((. (require :greeter) :hello) ...))
                        (print (workspace.greet))
                        workspace)}}}
```

`src/greeter.fnl` is an ordinary reusable module:

<!-- fino-readme:module -->
```fennel
(fn hello [name ...]
  "Return an editable greeting workspace for exactly one NAME."
  (assert (and (= :string (type name)) (= 0 (select :# ...)))
          "hello expects exactly NAME")
  (local workspace {: name})
  (fn greet []
    "Greet the workspace's current name without printing."
    (.. "Hello, " workspace.name "!"))
  (set workspace.greet greet)
  workspace)

{: hello}
```

From that project directory:

```sh
fino --tasks
fino --task-help hello
fino --task hello Ada
# Hello, Ada!
fino --no-init --no-history -i --task hello Ada
```

At the prompt, `workspace` is the actual returned table, not serialized output:

<!-- fino-readme:repl -->
```fennel
(h workspace.greet)
(i workspace)
(set workspace.name :Grace)
(workspace.greet)                 ; "Hello, Grace!"
(local greeter (require :greeter))
(h greeter.hello)
(s greeter.hello)
(greeter.hello :Lin)              ; call the same function directly
```

Tab completes live values and functions. `(h value)` shows help, `(s function)`
shows source, and `(i value)` inspects data. Use `,exit` to leave. A normal `fino`
launch starts the REPL; [startup files](docs/runtime-reference.md#startup-files)
let you load your own tools.

Task commands discover the nearest `fino.fnl` or `fino.toml`. Use
`fino --project /path/to/project --task hello Ada` from another directory.
Module paths are project-relative; relative data paths still use the caller cwd.
All Fino options precede `--task NAME`; everything after NAME is a literal task
argument, including `--help`. Use `--task-help NAME` for task metadata.

Listing/help never dispatch task bodies. Executable `fino.fnl` setup can run code;
keep optional imports inside functions. Data-only `fino.toml` offers static queries
without evaluating a VM or module. [Project documentation](docs/projects.md)
explains both formats, discovery, arguments and path rules.

## Compose tools with ordinary code

Fino's own [development tasks](docs/development-tasks.md) demonstrate the pattern:
`verify-rust` calls check, test and build in order, stops at the first failure,
and retains the original workspaces and native process statuses.

From the Fino checkout after building:

```sh
fino --project dev/fennel --tasks
fino --project dev/fennel --task verify-rust
fino --project dev/fennel -i --task verify-rust
```

These tasks default to `cargo` and the resolved Fino checkout. One argument
overrides Cargo; two override Cargo and root. The explicit form is
`fino --project dev --task verify-rust cargo ROOT`. This workflow verifies Rust;
the full PTY/codec acceptance gate is separate. Tasks use plain functions and
values, with no implicit dependency graph, scheduler or retries.

## Scripts and Lua libraries

```sh
fino script.fnl arg1
fino script.lua arg1
fino -i script.fnl arg1            # inspect successful returns in the REPL
printf '(print (+ 20 22))\n' | fino -
fino --check script.fnl
fino --compile -o script.lua script.fnl
```

Script returns stay unprinted unless you inspect them with `-i`; explicit output
belongs to the program. Compiling emits Lua source, not a dependency bundle.
`--check` skips runtime bodies, while Fennel compile-time macros can execute.
Extensionless executable scripts can use `#!/usr/bin/env fino`.

Compatible pure-Lua and Fennel modules load with ordinary `require`. Available
tooling modules include:

| Module | Purpose |
| --- | --- |
| [`fino.process`](docs/process.md) | Literal argv, capture or inherited output, cwd/env, native status and cooperative Unix cancellation |
| [`fino.fs`](docs/filesystem.md) | Explicit single or recursive directory creation with native errors |
| [`fino.cli`](docs/cli.md) | Reusable argv parsing and generated help, without automatic printing or host exit |
| [`fino.json`](docs/json.md) | Pinned Lua codec, explicit null and mutable array/object values |
| [`fino.toml`](docs/toml.md) | Pinned Lua codec with a reproducible compatibility patch, explicit container/temporal kinds |

Native C loading and general event-loop support remain deferred; compatibility
with the entire Lua ecosystem is not assumed. Third-party algorithms are reused
where practical, with documented pins, notices and delivery boundaries.

## Documentation

- [End-to-end quickstart](docs/quickstart.md): copied executable, scripts, tasks,
  live values, prepared libraries and compiled tools outside the checkout.
- [Project/task guide](docs/projects.md) and [Fennel project format](docs/fennel-project-loading.md).
- [Version identity](docs/cli-identity.md) covers informational flags and argument boundaries.
- [REPL and interpreter reference](docs/runtime-reference.md): startup, errors,
  paging, editors, rendering, reloads, script semantics and native objects.
- [Real tool walkthroughs](docs/reporting.md): reporting, [JSON output](docs/report-json.md)
  and an editable [TOML workspace](examples/toml/README.md).
- [Ordinary test tasks](examples/testing/README.md) reuse a pinned Lua engine, with
  [live result and delivery contracts](docs/testing.md).
- [Embed Fino in Rust](docs/embedding.md): public APIs, ownership and shutdown.
- [Roadmap](ROADMAP.md) and [development tasks](docs/development-tasks.md): selected
  work and the separate full acceptance gate.

## Before a first release

Reusable Lua-backed test tasks and their explicit compiled delivery are available.
The [copyable Fennel starter](examples/starter/README.md) supplies a textstats
command, ordinary tests and explicit check/test/build/verify tasks, with separate
source-project and compiled-command delivery. The roadmap separates these local
increments from publishing, installation and platform expansion.

A project license has not been selected or added yet. Third-party notices are
retained under `vendor/`; they do not choose a license for Fino's own code.
License selection, release artifacts and distribution policy remain decisions
to resolve before publishing.
