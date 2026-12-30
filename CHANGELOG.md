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
- `fino help` prints the usage text, like `fino --help`.

### Changed

- **Breaking:** `equal` in `@fino/test` compares plain tables and buffers by content and reports the path of the first difference. Two different tables with the same contents used to be unequal. To check that two values are the same table or buffer, use `assert(rawequal(a, b))`. [Test a Luau project](README.md#test-a-luau-project)
- **Breaking:** `fino` freezes Luau's builtin libraries before it loads a script, and so do `fino mcp serve` and `fino mcp publish`. An assignment that replaces or adds a member of a builtin library, such as `math.floor = f` or `function string.trim() end`, now raises an error where it used to take effect. So does an assignment to the metatable that strings share, such as `getmetatable("").__index = t`. Each library stays a plain frozen table. To extend one, use a table that falls back to it, such as `setmetatable({}, {__index = string})`, which also passes `fino check` in strict mode. A module binds the builtins' names when it loads, so `_G.math = t`, `_G.type = f` or `rawset(_G, "math", t)` no longer reaches modules that are already loaded, including the one that makes the assignment. `_G.math`, `loadstring` chunks and modules loaded afterwards see the new value. A module loads at its first `require`, in built apps and published MCP tools as in a source run, and `fino mcp serve` puts the builtins' names back after each call. In exchange Luau calls builtins directly and runs top-level loops as native code. `_G` is otherwise unchanged: it holds the builtins, so `rawget(_G, "bit32")` and `pairs(_G)` find them, and it has no metatable. Script globals, `print`, `require` and host globals stay live. A Rust host keeps writable builtins unless it calls `fino::freeze_builtins`, and can undo replaced names with `fino::restore_builtins`. [Builtins are read-only](README.md#builtins-are-read-only)
- Lua conversion reports a statement that adds to or replaces a member of a builtin library when the module loads, at its original location. It wraps a plain one-line fill-in such as `table.unpack = table.unpack or unpack` as `if not table.unpack then … end`, so that it assigns only a member that is missing. A fill-in in another form is converted unchanged and fails if it runs against Luau's own library. Positions that `fino check` and `fino build` report stay those of the Lua source. [Convert Lua modules experimentally](README.md#convert-lua-modules-experimentally)
- `InterruptHandle::install_vm_hook` leaves the VM's interrupt callback unset until an interrupt or an expired deadline is due, so busy Luau no longer pays for it at every loop. `InterruptHandle::remove_vm_hook` disconnects a handle while requests may still arrive.
