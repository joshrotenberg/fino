# Embed Fino in Rust

A Rust program can load Fino modules into its own Luau VM, call their functions and choose which capabilities they get.

## Add the dependency and call a function

Add this to your project’s `Cargo.toml`.

```toml
[dependencies]
fino = "0.1"
```

To use a checkout that shares a parent directory with your project, write `fino = { path = "../fino/crates/fino" }`.

SQLite and MCP support are on by default and add their dependencies to your build. Leave them out with `default-features = false, features = ["host"]`, and keep one of them with `features = ["sqlite"]` or `features = ["mcp"]` in place of `["host"]`. Fino 0.1.0 has no `host` feature, and `default-features = false` alone leaves both out there.

Keep such a checkout intact. Fino’s build script reads `Cargo.lock` and compiles sources from `vendor/luau-analysis/` at its root. A build for another target needs the C and C++ toolchain for the host as well. Import VM types such as `Lua`, `Function` and `Table` from `fino::mlua`.

Run the embedding example from the Fino checkout root.

<!-- sample: checkout -->

```sh
cargo run --locked --example embed
```

<!-- sample: output -->

```text
tea 18.00
tea 27.00
```

The example creates a table in its own Luau VM, loads the Fino module once with `fino::load_module(&lua, path)`, and saves its exported `refresh` function. The host changes the row quantity from 4 to 6 between calls. Both calls return the original table. The host controls its VM’s native codegen and can opt into the same process provider as the CLI through `fino::standard_context`. [Rust example](../../crates/fino/examples/embed.rs)

On Apple Silicon, the discount helper was executing natively immediately before and after the arithmetic with codegen enabled. The interpreter produced the same total. A [regression test](../../crates/fino/tests/milestone.rs) repeats both runs in fresh VMs.

## Leave out the operating system

The `host` feature holds everything that needs an operating system: processes, HTTP, TCP, file watches, the event loop, the `fino` command and Luau's native code generation. A Rust program that only runs and checks scripts can do without it and without its dependencies, such as Tokio, Hyper and Rustls.

```toml
[dependencies]
fino = { path = "../fino/crates/fino", default-features = false }
```

That build has the VM, the module loader, the type checker, `InterruptHandle`, bundles, the inline prompt behind `Repl`, and the modules that work on values: `array`, `base64`, `csv`, `gzip`, `hash`, `json`, `jsonrpc`, `path`, `regex`, `sse`, `task`, `time`, `toml` and `yaml`. `standard_io`, `environment` and `native_paths` make `ctx.io`, `ctx.env` and `ctx.path`. With the first two, `cli` works too. `standard_context` gives `ctx.task`, whose waits sleep in steps of at most 5 ms, and a `ctx.process` that holds only `exit`. Every module can still be required and checked. A call that needs a provider or a function the context lacks raises an error that says so, such as `process provider does not support process.run`.

Add `features = ["files"]` for `disk_filesystem`, which gives `ctx.fs` without `fs.watch`.

## Run a script from Rust

In Rust, `fino::load_entry(&lua, path)` returns an `Entry::Script(function)` for a file with the [`-- fino: script` marker](scripts.md#mark-a-file-as-a-script) or a `#!` line. Any other file is a module: the loader runs it without arguments and expects a table. A script is compiled without running it. Call `function.call::<mlua::Value>((&ctx, &argv))` in the same VM to run it with your providers and get the first returned value. Provide the services the script uses. If you change a loaded module into a script on disk, use a fresh VM to pick up the change. [Rust and CLI tests](../../crates/fino/tests/script.rs)

To get the line that raised an uncaught error, run the script with `fino::call::<mlua::Value>(&lua, &function, (&ctx, &argv))`, as the `fino` command does. It takes the same arguments and returns the same results as `function.call`. The two differ for a table that a script raises inside a Fino callback, such as `db:transaction` or `task.with_timeout`, and does not catch. With `function.call`, the traceback starts where that callback ended and leaves out the lines inside it. Strings and native errors keep their full traceback either way. The line is still missing when a table is caught and raised again before a Fino callback such as `db:transaction` or `task.with_timeout` has carried it. `task.scope` does this with a table raised in its body or in any of its tasks, so the traceback starts in the task module. A script does it with `coroutine.wrap`, or with `pcall` followed by `error`. [Tests](../../crates/fino/tests/scoped_errors.rs)

## Receive an exit

When a script calls [`process.exit`](errors.md#exit-with-a-status), a Rust host gets a `fino::ScriptExit` error value with the status and the message. The host process does not end. Call the script inside `InterruptHandle::run`, which returns the exit even when the script caught it. To stop the script at its next call after it catches one, install the handle's VM hook. [Tests](../../crates/fino/tests/script_exit.rs)

## Shorten caught errors

A host VM keeps mlua's full text for a native error that a script catches: a `runtime error:` prefix and a stack traceback. Call `fino::shorten_caught_errors(&lua)` to give scripts [the message alone](errors.md#catch-an-error), as the `fino` command does. The error value is the same either way, so `downcast_ref` finds the same types.

## Freeze the builtins

A host VM keeps Luau's writable builtins, and modules in it look every builtin up at run time. Call `fino::freeze_builtins(&lua)` to run modules at the speed of the `fino` command under [the same rules](builtins.md). Add your own members to a builtin library before the call. Do not replace an existing builtin before it, because Luau's direct calls would still run the original. The global table keeps its contents and any metatable you gave it, and your later changes to it still reach loaded modules, except for the builtins' names as described there. `fino::restore_builtins(&lua)` puts the builtins back under their names, for a host that runs separate requests in one VM. If a metatable you gave a library supplies a member through `__index`, a module reads that member once, when it loads. Modules in a VM that is in mlua's sandbox mode keep looking builtins up at run time.

## Measure native codegen throughput

The release benchmark uses the typed line-total transform and its strict Luau discount helper. Rust either calls the exported transform once per row or passes a batch to a Luau loop that calls the same transform. Run on a host with Luau native codegen support. [Benchmark](../../crates/fino/examples/bench_line_total.rs) · [Luau batch loop](../../crates/fino/examples/line-total/batch.luau)

<!-- sample: skip="it is a benchmark that needs a release build and runs for minutes" -->

```sh
cargo run --release --locked --bin fino -- check crates/fino/examples/line-total/batch.luau
cargo run --release --locked --example bench_line_total
```

Each mode loads the same code in a fresh VM and reuses 4,096 Rust-created row tables with varied prices and quantities. Untimed VM interrupt probes report how the transform, helper, and loop are executing at those checkpoints. The harness removes the probe before 32 warmup passes per workload. Each timed sample transforms 2,097,152 rows. The harness balances measurement order across eight samples per combination, resets totals before each sample, and checks every row's final total afterward. It reports median throughput and the minimum and maximum sample rates.

## Cancel a call and reuse the VM

<!-- sample: checkout -->

```sh
cargo run --locked --example embed_interrupt
```

<!-- sample: output -->

```text
...count=42...
```

The host installs an `InterruptHandle` on its VM, invokes the saved Luau function inside `interrupt.run`, and supplies a context containing only `io.write_line`. The callback tells the host when the slow call starts so another Rust thread can call `request()`. The host receives an `Interrupted` error, then invokes the same function in the same VM with the same table and gets `count=42`. The example uses channels and does not install signal handlers. An installed handle leaves the VM's interrupt callback unset until a request or an expired deadline is due, so busy Luau does not pay for it. To take the callback back while requests may still arrive, call `interrupt.remove_vm_hook(&lua)` rather than mlua's `remove_interrupt`. [Rust example](../../crates/fino/examples/embed_interrupt.rs) · [Luau script](../../crates/fino/examples/embed-interrupt.luau)
