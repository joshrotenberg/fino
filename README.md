# Fino

Fino is a Clojure-inspired Lisp that compiles to Luau. Its command-line runner and Rust library load the same modules. Functions, tables and multiple returns use Luau’s ordinary calling conventions.

## Run a script

Build from the root of this checkout with Rust and Cargo. The strict checker also needs `luau-analyze` on your path. On macOS it is included in the Homebrew `luau` package. The runner embeds Luau.

```sh
cargo build --locked
script=crates/fino/examples/line-total/main.clj
target/debug/fino check "$script"
target/debug/fino "$script" coffee
target/debug/fino emit "$script"
```

The script prints `coffee 18.00`. It imports a thread-last macro written in Fino and a discount function written in strict Luau. The type hint refers to the same `Row` type that the Luau library exports. [Script](crates/fino/examples/line-total/main.clj) · [Macro](crates/fino/examples/line-total/flow.clj) · [Luau module](crates/fino/examples/line-total/rows.luau)

```clojure
(fn [^rows.Row row]
  (->> row (rows.discount 10)))
```

`emit` shows the expanded call as `rows.discount(10, row)`. Changing `10` to `"ten"` makes `check` underline the string in the original pipeline. Checking expands macros and analyzes relative imports without running the application entry or its subprocesses. VM runtime errors in Fino functions currently report a line in the emitted Luau. The macOS milestone was verified with Luau analyzer 0.749.

A module exports a table. The CLI calls `main(ctx, argv)` by default or a named function in its `tasks` table. The program owns its output. Arguments after the file or selected task name pass through verbatim.

```sh
target/debug/fino task "$script" echo-args --help --
target/debug/fino task "$script" exit-code /bin/sh -c 'exit 7'
```

The first command prints `--help|--`. On Unix, the second prints `7`, the child's exit status. The example supplies a Luau declaration for the process API it uses. A host can inject its own context with that shape. [Context type](crates/fino/examples/line-total/host.luau)

## Embed in Rust

```sh
cargo run --locked --example embed
```

The example creates a table in its own Luau VM, loads the Fino module once with `fino::load_module(&lua, path)`, and saves its exported `refresh` function. The host changes the row quantity from 4 to 6 between calls. It prints `tea 18.00` and `tea 27.00`. Both calls return the original table. The host controls its VM’s native codegen and can opt into the same process provider as the CLI through `fino::standard_context`. [Rust example](crates/fino/examples/embed.rs)

On Apple Silicon, the discount helper was executing natively immediately before and after the arithmetic with codegen enabled. The interpreter produced the same total. A [regression test](crates/fino/tests/milestone.rs) repeats both runs in fresh VMs.

## Development

```sh
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
```

The active workspace member is `crates/fino`. Source-backed REPL reload and standalone executable packaging are later milestones. The previous Fennel prototype and its historical guides are available at the [pinned revision](https://github.com/joshrotenberg/fino/tree/f2be523b0f0f0a03a2bf72409d6c0ccf620d4c37).
