# Embed Fino in Rust

A Rust program can load Fino modules into its own Luau VM, call their functions and choose which capabilities they get.

## Add the dependency and call a function

If your Rust project and the `fino` checkout share a parent directory, add this to your project’s `Cargo.toml`.

```toml
[dependencies]
fino = { path = "../fino/crates/fino" }
```

Keep the checkout intact. Fino’s build script reads `Cargo.lock` and compiles sources from `vendor/luau-analysis/` at the checkout root. Import VM types such as `Lua`, `Function` and `Table` from `fino::mlua`.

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

The host installs an `InterruptHandle` on its VM, invokes the saved Luau function inside `interrupt.run`, and supplies a context containing only `io.write_line`. The callback tells the host when the slow call starts so another Rust thread can call `request()`. The host receives an `Interrupted` error, then invokes the same function in the same VM with the same table and gets `count=42`. The example uses channels and does not install signal handlers. [Rust example](../../crates/fino/examples/embed_interrupt.rs) · [Luau script](../../crates/fino/examples/embed-interrupt.luau)
