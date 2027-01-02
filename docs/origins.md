# Where the parts of Fino come from

This page lists what ships in the `fino` binary or builds it: where each part comes from, why it is there, and what is planned for it.

- **Standard library:** all modules are written for Fino and have a `@fino/` name, except `@lune/fs` and `@lune/process`. Those two are also written for Fino, with the function names of the Lune runtime.
- **Vendored code:** one source tree, the Luau type checker.
- **Rust crates:** the Luau VM, SQLite, TLS, and the parsers behind most data formats.
- **Lune and Lute:** Fino follows some of their names and behavior. Neither is a dependency.

The **Plan** columns are proposals, not promises.

| Plan | Meaning |
| --- | --- |
| Stays | No change of place, name or language |
| Name stays for now | The name can still change, and so can the implementation |
| Moves | Goes to another repository, or stops being importable by scripts |

## Names

These two rules hold for every built-in module today.

1. Everything Fino designs is `@fino/<name>`, whatever it is written in and whichever crate it uses. A module is named for what it does, not for the crate behind it.
2. Another project's prefix is only for compatibility. Such a module has the names, arguments and results of one pinned release and lists where it differs. It calls a `@fino/` provider and offers nothing that `@fino/` lacks.

`@lune/fs` and `@lune/process` keep their names for now, so that a Lune script does not have to change its imports. This is the current choice and can change.

New projects use `@fino/`, as the [roadmap](runtime-plan.md#lune-and-lute-coverage) says.

Two more rules are proposed:

- Scripts cannot import a module that only other standard modules need. Five modules below do not follow this yet.
- A third-party Luau library does not ship under its own name. It is a [local dependency](local-lua-dependencies.md) of the project that uses it.

## Standard modules

"Luau and Rust" is a typed Luau module over a Rust provider. "Rust" is a native module whose Luau file declares the types. "Built on" names the main crates, and [Rust crates](#rust-crates) has them all. [How a module is put together](runtime-namespaces.md#trace-a-built-in-module)

### For scripts

| Module | Written in | Built on | Why it ships | Plan |
| --- | --- | --- | --- | --- |
| `@fino/array` | Luau | | Map, filter, group and sort | Stays |
| `@fino/base64` | Rust | `base64` | The crate covers the edge cases | Stays |
| `@fino/cli` | Luau | | Reads the command line of a script into typed values | Stays |
| `@fino/csv` | Rust | `csv` | The crate covers the edge cases | Stays |
| `@fino/env` | Luau and Rust | Rust's standard library | Reads the process environment | Stays |
| `@fino/fs` | Luau and Rust | `glob`, `notify`, `rustix`, `tempfile` | System calls. Line reading and walking are Luau | Stays |
| `@fino/gzip` | Rust | `flate2` | The crate covers the edge cases | Stays |
| `@fino/hash` | Luau and Rust | `sha2` | The crate is fast and tested | Stays |
| `@fino/host` | Rust | | Types the context and arguments of a script | Stays |
| `@fino/http` | Luau and Rust | `httparse`, `hyper`, `mio`, `rustls`, `tokio`, `tokio-tungstenite` | Sockets and TLS. The server loop is Fino's own | Stays |
| `@fino/io` | Luau and Rust | `rustix` | Standard input, output and error | Stays |
| `@fino/json` | Rust | `serde_json` | The codec is Fino's own, for speed. The crate handles what the codec declines, and words the errors | Stays |
| `@fino/jsonrpc` | Rust | `serde_json` | The REPL service uses the same code | Stays |
| `@fino/mcp` | Luau and Rust | `tower-mcp` | The protocol is large and has a maintained crate | Stays |
| `@fino/path` | Luau and Rust | Rust's standard library | Rust knows the path rules of each platform | Stays |
| `@fino/process` | Luau and Rust | `libc`, `rustix` | Starts, signals and cleans up child processes | Stays |
| `@fino/regex` | Rust, and one function in Luau | `regex` | The crate's searches take linear time | Stays |
| `@fino/sqlite` | Luau and Rust | `rusqlite`, SQLite | A database that needs no server | Stays |
| `@fino/sse` | Luau | `@fino/http` | Reads server-sent events | Stays |
| `@fino/task` | Luau and Rust | | Scopes, deadlines and cancellation. The scheduler is Fino's own | Stays |
| `@fino/tcp` | Luau and Rust | `rustls`, `tokio` | Sockets and TLS | Stays |
| `@fino/test` | Luau | | Assertions for `fino test` | Stays |
| `@fino/time` | Rust | `time` | The crate covers the edge cases | Stays |
| `@fino/toml` | Rust | `toml`, `toml_parser`, `toml_writer` | The crates cover the edge cases | Stays |
| `@fino/yaml` | Rust | `saphyr-parser` | The crate parses. Fino builds the values and writes YAML itself | Stays |

### Behind other modules

Other modules import the `-types` modules as well.

| Module | Written in | Belongs to | Plan |
| --- | --- | --- | --- |
| `@fino/array-sort` | Luau | `@fino/array` | Moves out of reach of scripts |
| `@fino/context-check` | Luau | The modules that take `ctx` | Moves out of reach of scripts |
| `@fino/env-types` | Luau | `@fino/env` | Stays. Scripts use it to name types |
| `@fino/fs-types` | Luau | `@fino/fs` | Stays. Scripts use it to name types |
| `@fino/fs-walk` | Luau | `@fino/fs` | Moves out of reach of scripts, after `@fino/fs` exports a type for what `fs.walk` returns |
| `@fino/fs-watch` | Luau | `@fino/fs` | Moves out of reach of scripts, after `@fino/fs` exports its `Watch` type |
| `@fino/hash-core` | Rust | `@fino/hash` | Stays. Scripts already cannot import it |
| `@fino/io-types` | Luau | `@fino/io` | Stays. Scripts use it to name types |
| `@fino/path-types` | Luau | `@fino/path` | Stays. Scripts use it to name types |
| `@fino/sse-parser` | Rust | `@fino/sse` | Moves out of reach of scripts |
| `@fino/task-channel` | Luau | `@fino/task` | Stays. Scripts already cannot import it |
| `@fino/task-core` | Rust | `@fino/task` | Stays. Scripts already cannot import it |
| `@fino/task-types` | Luau | `@fino/task` | Stays. Scripts use it to name types |

### Names from other runtimes

| Module | Follows | What it covers | Why it ships | Plan |
| --- | --- | --- | --- | --- |
| `@lune/fs` | [Lune 0.11.2](https://github.com/lune-org/lune/tree/v0.11.2) | `readFile` and `readDir`, 2 of 11 functions | A Lune script keeps its import line | Name stays for now. A possible later step is to rewrite it in Luau over the `@fino/fs` provider and add the other functions |
| `@lune/process` | [Lune 0.11.2](https://github.com/lune-org/lune/tree/v0.11.2) | `exec`, 1 of 3 functions, and none of the values such as `args` and `env` | A Lune script keeps its import line | Name stays for now. A possible later step is to rewrite it in Luau over the `@fino/process` provider and add the rest |

Fino has no module under Lute's `@std/` or `@lute/`. One that is added later follows the same rules. The goal is to cover the runtime libraries of both projects. [Scope](runtime-plan.md#lune-and-lute-coverage) · [Measured differences](runtime-compatibility.md)

## Vendored code

A copy in `vendor/` is updated by hand, so it is the last choice: no crate has the code, and its version has to match another part exactly.

| Path | Comes from | Why it is here | Plan |
| --- | --- | --- | --- |
| [`vendor/luau-analysis`](../vendor/luau-analysis/README.md) | [Luau 0.748](https://github.com/luau-lang/luau/tree/0.748), with small changes that its README lists | `fino check` runs the type checker in the binary. The crate with the VM does not include it, and both must be the same release. The scheduler and `@fino/json` use the VM headers in it | Stays. Changes together with `luau0-src` |
| [`vendor/taro`](../vendor/taro/README.md) | [Taro 0.3.0](https://github.com/fino-run/taro/tree/v0.3.0), unedited | Fino compiles `.taro` files when it loads them. Taro is a separate project of Fino's maintainer and is not a crate | Stays. Changes with each Taro release that Fino takes |

## Rust crates

These are the direct dependencies in [`crates/fino/Cargo.toml`](../crates/fino/Cargo.toml) and [`crates/fino-convert/Cargo.toml`](../crates/fino-convert/Cargo.toml), without those that only tests use. `Cargo.lock` has the versions and the crates below them. [License notices](../release/notices)

| Crates | Used for | Plan |
| --- | --- | --- |
| `mlua`, `mlua-sys`, `luau0-src` | The Luau VM, compiler and native code | Stays |
| `full_moon` | Finds imports, reads code in the REPL and, in `fino-convert`, converts Lua | Stays |
| `fino-convert` | Fino's own crate, behind the `lua-conversion` feature, which is off by default | Stays |
| `serde`, `serde_json` | JSON, and the reports and files of the commands | Stays |
| `base64`, `csv`, `flate2`, `regex`, `sha2`, `time` | The modules of the same purpose | Stays |
| `toml`, `toml_parser`, `toml_writer` | `@fino/toml` and `fino.toml` | Stays |
| `saphyr-parser` | `@fino/yaml` | Stays |
| `rusqlite` | `@fino/sqlite`, behind the `sqlite` feature. It includes SQLite | Stays |
| `hyper`, `hyper-util`, `http-body-util`, `httparse`, `fluent-uri` | HTTP | Stays |
| `tokio-tungstenite`, `futures-util` | WebSockets | Stays |
| `rustls`, `tokio-rustls`, `webpki-roots` | TLS and the trusted root certificates | Stays |
| `mio`, `socket2`, `tokio` | Sockets and waiting for them | Stays |
| `tower-mcp`, `async-trait`, `axum`, `reqwest` | MCP client and server, behind the `mcp` feature. `tower-mcp` is a separate project of Fino's maintainer | Stays |
| `glob`, `notify`, `tempfile` | File patterns, file watching and temporary files | Stays |
| `errno`, `libc`, `rustix`, `signal-hook`, `windows-sys` | System calls and signals | Stays |
| `rustyline`, `unicode-segmentation` | Line editing in the REPL | Stays |
| `libsui`, `object` | Puts a script into an executable for `fino build` | Stays |
| `cc` | Compiles the vendored code and Fino's own C++ in `crates/fino/native` when Fino is built | Stays |

## In the repository, not in the binary

| Path | Comes from | Why it is here | Plan |
| --- | --- | --- | --- |
| [`lib/lua-wrapper-host`](../lib/lua-wrapper-host) | Written for Fino. It answers to the names `luv` and `dkjson`, which the Codex and Claude Lua wrappers import, and contains neither library. It also stands in for their standard input modules | Runs those two wrappers on Fino | Moves to the repositories of the wrappers |

## How a plan is chosen

- Luau is the default. Rust is for a part that makes system calls, enforces a limit, runs without a VM, uses an existing crate or has a measured need for speed.
- Applications, and code that knows one provider or service, live outside the runtime.
- A part that does not fit is moved when its interface changes, when it has a bug or when a measurement calls for it. The difference alone is not a reason.

[The questions for a new module](runtime-namespaces.md#proposing-a-namespace)

## Keep this page current

[`tests/origins.rs`](../crates/fino/tests/origins.rs) fails when:

- a standard module, a directory in `vendor/` or a direct dependency has no row here, or has two
- a row names something that is gone, or has no plan
- a module outside `@fino/` is not under "Names from other runtimes"
