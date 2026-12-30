# Convert Lua modules

Fino runs Luau. An optional feature translates modules written for Lua 5.1 or 5.4, so that a Luau script can load them.

## Convert one file

Lua conversion is experimental. Build it from source with `cargo build --locked -p fino --features lua-conversion`.

<!-- sample: skip="it needs the lua-conversion feature, which CI does not build" -->

```sh
fino convert --from lua54 legacy.lua > legacy.luau
fino convert --json --from lua54 legacy.lua
```

The explicit command converts one file without executing it. The JSON response includes the Luau source and a 1-based line map. The standalone `fino-convert` Rust crate exposes the same VM-free `convert_module` function. A Fino build with the feature also re-exports it as `fino::lua_conversion`. Emitted modules can run in a build without conversion support.

For conversion on load, put `-- fino: lua51` or `-- fino: lua54` on the first nonblank line of a `.lua` file after any shebang and import it with a relative path, such as `require("./legacy.lua")`. Fino applies this opt-in when running, checking, or bundling the importing script. Marked source emits a `-- fino: aot` header that gives the resulting module an untyped boundary in `fino check`. Type annotations in a strict Luau caller still check its uses of the module. Unmarked compatible Lua files can use Fino's ordinary Luau loader.

The experimental converter accepts a subset of Lua 5.1 and 5.4 and emits code with Luau runtime semantics. It preserves Lua 5.1's literal interpretation of legacy escape spellings such as `\x` and `\z`, supports single initialized Lua 5.4 `<const>` locals, and reports some incompatible constructs at their original locations. Source must use LF or CRLF line endings. Lua 5.4 integer arithmetic, proper tail calls, automatic LuaRocks package resolution, and native Lua extension modules are outside this preview's compatibility contract. [Stock Lua and LuaRocks qualification](../../crates/fino/examples/lua-conversion-rocks)

## Convert an in-memory Lua graph from Rust

`fino::lua_conversion::convert_graph` takes a logical entry path and a caller-owned resolver. Supply each module's source, Lua dialect, and resolved import map, including imports deferred inside functions. It returns converted modules and per-module source maps without opening files or starting a VM. Use `fino::bundle::pack_lua_graph` to serialize that graph as a source bundle. [Two-module Rust example](../../crates/fino/examples/lua_graph_bundle.rs)

<!-- sample: skip="it needs the lua-conversion feature, which CI does not build" -->

```sh
cargo run --locked -p fino --features lua-conversion --example lua_graph_bundle -- emit graph.fino
cargo run --locked -p fino --example lua_graph_bundle -- run graph.fino
```

The first command writes the bundle and prints its source maps as JSON. The second loads it in a fresh VM with conversion disabled and prints `42`. The bundle can also be loaded by calling `fino::bundle::SourceBundle::parse` and `load_module` in a Rust application.
