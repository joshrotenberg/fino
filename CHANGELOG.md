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
- A [cookbook](crates/fino/examples/cookbook) of a hundred everyday scripts.
- `fino check` errors for an unknown key in a standard module's option table, and for a missing module function by module name.
- `fino help` prints the usage text, like `fino --help`.
- A run-time error that names the function when a standard module function is called without the script context.

### Changed

<<<<<<< HEAD
- **Breaking:** `fino` freezes Luau's builtin libraries before it loads a script, and so do `fino mcp serve` and `fino mcp publish`. An assignment that replaces or adds a member of a builtin library, such as `math.floor = f` or `function string.trim() end`, now raises an error where it used to take effect. So does an assignment to the metatable that strings share, such as `getmetatable("").__index = t`. Each library stays a plain frozen table. To extend one, use a table that falls back to it, such as `setmetatable({}, {__index = string})`, which also passes `fino check` in strict mode. A module binds the builtins' names when it loads, so `_G.math = t`, `_G.type = f` or `rawset(_G, "math", t)` no longer reaches modules that are already loaded, including the one that makes the assignment. `_G.math`, `loadstring` chunks and modules loaded afterwards see the new value. A module loads at its first `require`, in built apps and published MCP tools as in a source run, and `fino mcp serve` puts the builtins' names back after each call. In exchange Luau calls builtins directly and runs top-level loops as native code. `_G` is otherwise unchanged: it holds the builtins, so `rawget(_G, "bit32")` and `pairs(_G)` find them, and it has no metatable. Script globals, `print`, `require` and host globals stay live. A Rust host keeps writable builtins unless it calls `fino::freeze_builtins`, and can undo replaced names with `fino::restore_builtins`. [Builtins are read-only](docs/guide/builtins.md)
- Lua conversion reports a statement that adds to or replaces a member of a builtin library when the module loads, at its original location. It wraps a plain one-line fill-in such as `table.unpack = table.unpack or unpack` as `if not table.unpack then … end`, so that it assigns only a member that is missing. A fill-in in another form is converted unchanged and fails if it runs against Luau's own library. Positions that `fino check` and `fino build` report stay those of the Lua source. [Convert Lua modules experimentally](docs/guide/lua-conversion.md)
=======
- **Breaking:** `equal` in `@fino/test` compares plain tables and buffers by content and reports the path of the first difference. Two different tables with the same contents used to be unequal. To check that two values are the same table or buffer, use `assert(rawequal(a, b))`. [Test a Luau project](docs/guide/testing.md)
- **Breaking:** `fino` freezes Luau's builtin libraries before it loads a script, and so do `fino mcp serve` and `fino mcp publish`. An assignment that replaces or adds a member of a builtin library, such as `math.floor = f` or `function string.trim() end`, now raises an error where it used to take effect. So does an assignment to the metatable that strings share, such as `getmetatable("").__index = t`. Each library stays a plain frozen table. To extend one, use a table that falls back to it, such as `setmetatable({}, {__index = string})`, which also passes `fino check` in strict mode. A module binds the builtins' names when it loads, so `_G.math = t`, `_G.type = f` or `rawset(_G, "math", t)` no longer reaches modules that are already loaded, including the one that makes the assignment. `_G.math`, `loadstring` chunks and modules loaded afterwards see the new value. A module loads at its first `require`, in built apps and published MCP tools as in a source run, and `fino mcp serve` puts the builtins' names back after each call. In exchange Luau calls builtins directly and runs top-level loops as native code. `_G` is otherwise unchanged: it holds the builtins, so `rawget(_G, "bit32")` and `pairs(_G)` find them, and it has no metatable. Script globals, `print`, `require` and host globals stay live. A Rust host keeps writable builtins unless it calls `fino::freeze_builtins`, and can undo replaced names with `fino::restore_builtins`. [Builtins are read-only](README.md#builtins-are-read-only)
- Lua conversion reports a statement that adds to or replaces a member of a builtin library when the module loads, at its original location. It wraps a plain one-line fill-in such as `table.unpack = table.unpack or unpack` as `if not table.unpack then … end`, so that it assigns only a member that is missing. A fill-in in another form is converted unchanged and fails if it runs against Luau's own library. Positions that `fino check` and `fino build` report stay those of the Lua source. [Convert Lua modules experimentally](README.md#convert-lua-modules-experimentally)
>>>>>>> origin/main
- `InterruptHandle::install_vm_hook` leaves the VM's interrupt callback unset until an interrupt or an expired deadline is due, so busy Luau no longer pays for it at every loop. `InterruptHandle::remove_vm_hook` disconnects a handle while requests may still arrive.
- `json.decode` and `json.encode` read and write Luau values directly, with no intermediate tree. Decoding is 3 to 4 times as fast and encoding 3 to 5 times as fast on documents of 0.6 to 2 MB. Results, error messages and their positions are unchanged.
- A build without the `mcp` feature decodes a JSON object's keys in document order, as builds with it already did. It used to insert them sorted.
- On x86-64 GNU/Linux the `fino` binary links the C++ and unwinding runtimes statically, so it needs only `libc` and `libm` at run time and starts about 0.5 ms sooner. Set `FINO_DEFAULT_LINK=1` or `FINO_DEFAULT_LINK=true` when building to keep the shared libraries.
- `fino` loads its standard modules from bytecode compiled with the binary and runs them in the interpreter. A script that imports seven of them starts in about 3 ms where it took 11 ms. `fino::use_prebuilt_standard_modules` does the same for an embedding VM that compiles with `fino::standard_module_compiler`. An executable made by `fino build` does not start sooner yet: it loads the standard modules it bundles as before. A build for another target now needs a C++ compiler for the host too.
- The `dist` Cargo profile builds the runner for distribution: `cargo build --locked --profile dist -p fino`. The binary is a third smaller than a `--release` build.
