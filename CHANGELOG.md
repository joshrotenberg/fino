# Changelog

Notable changes to Fino. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Fino has not had a public release, so everything is under Unreleased.

## Unreleased

The first release, 0.1.0, is planned as a preview of the Luau runtime and project automation. [Release scope](https://github.com/joshrotenberg/fino/issues/137)

### Added

- A CLI that runs, checks and tests Luau, with an embedded Luau analyzer, a REPL and a debugger over stdio.
- A typed standard library under `@fino/*` for files, paths, processes, tasks, HTTP, TCP, JSON, CSV, TOML, YAML, regular expressions, time, hashing, gzip and base64.
- Project tasks and watch mode.
- Standalone executables in source and bytecode form.
- A Rust embedding API.
- Optional features: MCP over stdio and Streamable HTTP (`mcp`), SQLite (`sqlite`) and experimental Lua source conversion (`lua-conversion`).
- A [cookbook](crates/fino/examples/cookbook) of ten everyday scripts.

### Changed

- `json.decode` and `json.encode` read and write Luau values directly, with no intermediate tree. Decoding is 3 to 4 times as fast and encoding 3 to 5 times as fast on documents of 0.6 to 2 MB. Results, error messages and their positions are unchanged.
- A build without the `mcp` feature decodes a JSON object's keys in document order, as builds with it already did. It used to insert them sorted.
- On x86-64 GNU/Linux the `fino` binary links the C++ and unwinding runtimes statically, so it needs only `libc` and `libm` at run time and starts about 0.5 ms sooner. Set `FINO_DEFAULT_LINK=1` or `FINO_DEFAULT_LINK=true` when building to keep the shared libraries.
- `fino` loads its standard modules from bytecode compiled with the binary and runs them in the interpreter. A script that imports seven of them starts in about 3 ms where it took 11 ms. `fino::use_prebuilt_standard_modules` does the same for an embedding VM that compiles with `fino::standard_module_compiler`. An executable made by `fino build` does not start sooner yet: it loads the standard modules it bundles as before. A build for another target now needs a C++ compiler for the host too.
- The `dist` Cargo profile builds the runner for distribution: `cargo build --locked --profile dist -p fino`. The binary is a third smaller than a `--release` build.
