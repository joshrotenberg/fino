# Fino

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/fino-dark.svg">
    <img src="assets/logo/fino.svg" alt="Fino" width="320">
  </picture>
</p>

Fino is a standalone Luau runtime for scripting, project automation, and agent tools. One binary holds the CLI and a REPL, a type checker, typed standard libraries, a test runner, project tasks and standalone builds. It can be embedded in Rust, and MCP over stdio and Streamable HTTP is opt-in.

[Luau](https://luau.org) is a small language based on Lua, with optional types. Fino scripts read files, run commands, call HTTP APIs, use SQLite and handle JSON, CSV, TOML and YAML without installing packages.

**[Read the documentation](https://joshrotenberg.com/fino/)**: guides, a cookbook and a reference page for each module, with search.

## Install

Archives for macOS 15 arm64 and x86-64 Linux with glibc 2.34 or newer are on the [releases page](https://github.com/joshrotenberg/fino/releases). [Install from an archive](docs/guide/install.md#install-from-an-archive)

If it has none for your system, or you want the newest changes, build from a checkout with the Rust 1.100.1 toolchain installed through rustup and a native C/C++ toolchain with C++17 support.

<!-- sample: skip="it clones the repository and compiles for several minutes, and CI builds the same package" -->

```sh
git clone https://github.com/joshrotenberg/fino
cd fino
cargo +1.100.1 build --release --locked -p fino --bin fino
```

Copy `target/release/fino` to a directory on your `PATH`. It needs no other files. [Install details](docs/guide/install.md)

## A first script

Save this as `shopping.luau`. It keeps a list in a JSON file.

<!-- sample: file=shopping.luau -->

```luau
--!strict
local fs = require("@fino/fs")
local host = require("@fino/host")
local json = require("@fino/json")
local ctx, argv = host.arguments(...)

local FILE = "shopping.json"
local items: {string} = {}
if fs.metadata(ctx, FILE) ~= nil then
    items = json.decode(fs.read(ctx, FILE)) :: {string}
end
if argv[1] ~= nil then
    table.insert(items, argv[1])
    fs.write(ctx, FILE, json.encode(items))
end
for number, item in items do
    print(number, item)
end
```

Check it, then run it. The check finds type errors without running the script, and prints nothing when there are none.

```sh
fino check shopping.luau
fino shopping.luau "bread"
fino shopping.luau "milk"
```

<!-- sample: output -->

```text
1	bread
1	bread
2	milk
```

- `...` holds the two values that Fino passes to the script. `host.arguments` gives them their types.
- `argv` holds the arguments, and `argv[1]` is the first.
- `ctx` gives the script access to files, processes and the network. Pass it to the functions that need it.
- An error that nothing catches is printed to standard error, and the exit status is 1. [`process.exit`](docs/guide/errors.md#exit-with-a-status) chooses another status.

Turn the script into one executable that runs without Fino.

```sh
fino build shopping.luau -o shopping
./shopping "green tea"
```

[Your first script](docs/guide/first-script.md) explains each step, with a short introduction to Luau.

## Guides

| Task | Guide |
| --- | --- |
| Read arguments, flags, environment variables and standard input | [Arguments, environment, input and output](docs/guide/arguments.md) |
| Split a script into modules, or make it a command | [Scripts and modules](docs/guide/scripts.md) |
| Read, write, copy and search files | [Files and directories](docs/guide/files.md) |
| Run other programs | [Run commands](docs/guide/commands.md) |
| Run several commands at once, wait and set time limits | [Run things at the same time](docs/guide/concurrency.md) |
| Read and write data | [JSON](docs/guide/json.md), [CSV](docs/guide/csv.md), [TOML and YAML](docs/guide/toml-yaml.md) |
| Search text and work with dates | [Text, time and bytes](docs/guide/text-and-bytes.md) |
| Call an API or serve one locally | [HTTP requests and servers](docs/guide/http.md) |
| Keep data in a database | [SQLite](docs/guide/sqlite.md) |
| Catch errors and set the exit status | [Errors and exit status](docs/guide/errors.md) |
| Find mistakes before running | [Check a script](docs/guide/checking.md) |
| Write and run tests | [Test a project](docs/guide/testing.md) |
| Name the jobs of a project | [Project tasks](docs/guide/tasks.md) |
| Send a program to someone | [Build an executable](docs/guide/build.md) |
| Call Fino from Rust | [Embed Fino in Rust](docs/guide/embedding.md) |
| Serve and call MCP tools | [MCP tools](docs/guide/mcp.md) |

[All pages](docs/SUMMARY.md) · [Cookbook of small scripts](crates/fino/examples/cookbook) · [Module reference](docs/reference/README.md) · [Standard library source](crates/fino/stdlib)

The module reference describes every function with its options, limits and errors. `fino doc` lists the modules in a terminal, `fino doc fs` prints a page and `fino doc fs.read` prints one entry.

## Status

Fino 0.1.0 is a preview, so names and options can still change between releases. The [changelog](CHANGELOG.md) marks breaking changes from 0.1.0 on. Two known limits of the preview:

- `fino check` reports an unknown key only in an option table written where the checker knows its type, such as the call itself. Most providers also reject an unknown key when the script runs. [Checked options](docs/check-diagnostics.md#option-keys-and-module-functions)
- The CSV decoder accepts unterminated quoted fields and can treat later records as part of the same field. Validate input separately when your workflow must reject malformed CSV. [CSV](docs/guide/csv.md#rules-of-the-format)

The [runtime roadmap](docs/runtime-plan.md) tracks Lune and Lute compatibility, Bun-style workflows, and agent namespaces.

## Development

Start with the [contributor guide](CONTRIBUTING.md). The runtime is in `crates/fino`. The [project page](docs/guide/contributing.md) links the plans, the review records and the history.

## License

Fino-owned work is available under the [MIT License](LICENSE-MIT) or the
[Apache License, Version 2.0](LICENSE-APACHE), at your option. Third-party
components retain their own licenses.
