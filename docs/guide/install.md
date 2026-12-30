# Install Fino

There is no published release yet, so build Fino from a checkout. You need Git, the Rust 1.100.1 toolchain installed through [rustup](https://rustup.rs), and a native C and C++ toolchain with C++17 support.

<!-- sample: skip="it clones the repository and compiles for several minutes, and CI builds the same package" -->

```sh
git clone https://github.com/joshrotenberg/fino
cd fino
rustup toolchain install 1.100.1
cargo +1.100.1 build --release --locked -p fino --bin fino --features mcp,sqlite
```

The binary is `target/release/fino`. Copy it to a directory on your `PATH`, for example `~/.local/bin`. It needs no other files. The rest of this book calls it `fino`.

```sh
fino --version
```

<!-- sample: output -->

```text
fino 0.1.0
```

## Optional features

Three parts are optional and chosen at build time with `--features`.

| Feature | What it adds |
| --- | --- |
| `sqlite` | The `@fino/sqlite` module. SQLite itself is part of the binary. |
| `mcp` | The `@fino/mcp` module and the `fino mcp` commands. Pass `--mcp` when you run them. |
| `lua-conversion` | `fino convert`, which translates [Lua modules](lua-conversion.md). |

## Archives

The planned 0.1.0 archives target macOS 15 arm64 and Ubuntu 24.04 Linux x86-64 with the `mcp,sqlite` features. Public hosted qualification and reviewed archives are pending. [Archive install instructions](../../release/QUICKSTART.md) · [Local release rehearsal](../../release/README.md#local-rehearsal)

## Platforms

Every change is tested on macOS and Linux. The tests also run on Windows, where they are not yet required to pass. The parts that start other programs, `@fino/process` and the MCP launcher, need macOS or Linux.

## Try it from the checkout

From the checkout root, check and run an example.

<!-- sample: checkout -->

```sh
fino check crates/fino/examples/script.luau
fino crates/fino/examples/script.luau
```

The check succeeds silently and the script prints one line.

<!-- sample: output -->

```text
hello, Luau
```

To change Fino itself, start with the [contributor guide](../../CONTRIBUTING.md).
