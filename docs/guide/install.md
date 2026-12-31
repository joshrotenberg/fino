# Install Fino

Fino is one executable. Take it from a release archive, or build it from a checkout of the repository.

## Install from an archive

The [releases page](https://github.com/joshrotenberg/fino/releases) has an archive for each of these systems, with the `mcp` and `sqlite` features. If it has none for your system, [build from a checkout](#build-from-a-checkout).

| System | Archive |
| --- | --- |
| macOS 15 or newer, Apple silicon | `fino-0.1.0-macos-arm64.tar.gz` |
| Linux, x86-64, with glibc 2.34 or newer, such as Ubuntu 22.04 or Debian 12 | `fino-0.1.0-linux-x86_64.tar.gz` |

Download the archive and `SHA256SUMS` to one directory. Check the archive, extract it and copy `fino` to a directory on your `PATH`. This uses `~/.local/bin`:

<!-- sample: skip="it needs a downloaded archive" -->

```sh
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf fino-0.1.0-linux-x86_64.tar.gz
mkdir -p ~/.local/bin
cp fino-0.1.0-linux-x86_64/fino ~/.local/bin/
```

On macOS, use the macOS file name and `shasum -a 256` in place of `sha256sum`. The macOS binary is not notarized by Apple. If macOS refuses to open a copy that a browser downloaded, remove the mark the browser left:

<!-- sample: skip="it needs a downloaded archive" -->

```sh
xattr -d com.apple.quarantine ~/.local/bin/fino
```

The archive also holds the licenses and a small example. [Run Fino from the archive](../../release/QUICKSTART.md)

## Build from a checkout

You need Git, the Rust 1.100.1 toolchain installed through [rustup](https://rustup.rs), and a native C and C++ toolchain with C++17 support.

<!-- sample: skip="it clones the repository and compiles for several minutes, and CI builds the same package" -->

```sh
git clone https://github.com/joshrotenberg/fino
cd fino
rustup toolchain install 1.100.1
cargo +1.100.1 build --release --locked -p fino --bin fino
```

The binary is `target/release/fino`. Copy it to a directory on your `PATH`, for example `~/.local/bin`. The rest of this book calls it `fino`.

The binary needs no other files from the checkout. On x86-64 Linux it uses two libraries of the system, `libc` and `libm`, which are parts of glibc. It needs a glibc about as new as that of the system it was built on. A debug build made on Ubuntu 24.04 asks for version 2.39, so it does not start on a distribution with an older one. Alpine Linux has no glibc, so such a build does not run there. Build on the oldest distribution you want to support, and run `ldd` on the binary to list the libraries.

```sh
fino --version
```

<!-- sample: output -->

```text
fino 0.1.0
```

## Build features

These parts are Cargo features, chosen at build time.

| Feature | Default | What it adds |
| --- | --- | --- |
| `host` | On | The `fino` command, processes, HTTP, TCP and file watches. `sqlite` and `mcp` turn it on. |
| `sqlite` | On | The `@fino/sqlite` module. SQLite itself is part of the binary. |
| `mcp` | On | The `@fino/mcp` module and the `fino mcp` commands. Pass `--mcp` when you run them. |
| `lua-conversion` | Off | `fino convert`, which translates [Lua modules](lua-conversion.md). |

Add a feature with `--features lua-conversion`. To leave out SQLite and MCP, use `--no-default-features --features host`. To leave out one of them, name the other one: `--no-default-features --features sqlite`. Without `host` there is only [the Rust library](embedding.md#leave-out-the-operating-system).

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
