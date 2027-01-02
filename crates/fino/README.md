# Fino

Fino is a standalone Luau runtime for scripting, project automation, and agent tools. One binary holds the CLI and a REPL, a type checker, typed standard libraries, a test runner, project tasks and standalone builds. It can be embedded in Rust, and MCP over stdio and Streamable HTTP is opt-in.

Fino 0.x is a preview, so names and options can still change between releases.

## Install

A release has archives for macOS 15 arm64 and x86-64 Linux with glibc 2.34 or newer. Cargo builds the same command on other systems. It needs Rust 1.100.1 or newer and a native C and C++ toolchain with C++17 support:

```sh
LUAU_CXXFLAGS=-DNDEBUG cargo install --locked fino
```

[Install guide](https://fino-run.github.io/fino/guide/install.html)

## Run a script

```luau
--!strict
local host = require("@fino/host")
local fs = require("@fino/fs")
local ctx = host.arguments(...)

fs.write(ctx, "hello.txt", "hello, Luau\n")
print(#fs.read(ctx, "hello.txt"))
```

```sh
fino check hello.luau
fino hello.luau
```

It prints `12`.

## Links

- [Documentation](https://fino-run.github.io/fino/)
- [Embed Fino in Rust](https://fino-run.github.io/fino/guide/embedding.html)
- [Changelog](https://github.com/fino-run/fino/blob/main/CHANGELOG.md)
- [Source](https://github.com/fino-run/fino)

## License

[MIT](https://github.com/fino-run/fino/blob/main/LICENSE-MIT) or [Apache-2.0](https://github.com/fino-run/fino/blob/main/LICENSE-APACHE), at your option. The crate contains a modified copy of the Luau analyzer under its own MIT license, in `package/luau-analysis`.
