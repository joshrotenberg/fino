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

Lua wrappers that expect `luv`, `dkjson` or POSIX stdin can load Fino's shared Luau host through [local dependencies](../local-lua-dependencies.md#scoped-wrapper-host).

## Changes to builtin libraries

A Lua module cannot add to `string`, `table` or another builtin library, because [Fino's builtins are read-only](builtins.md). Conversion checks the statements that run when the module loads.

| Lua statement | Conversion |
| --- | --- |
| A recognised fill-in on one line, such as `table.unpack = table.unpack or unpack` | Wrapped as `if not table.unpack then … end` on the same line, wherever the statement is. Luau has the member, so nothing is assigned. If another module has put its own table under the library's name, the statement fills in what that table lacks |
| A fill-in in any other form, such as `table.unpack = table.unpack or compat["unpack"]` | Converted unchanged and not reported, unless it is a statement that adds to or replaces a library member at the module's top level, such as `table.unpack = (table).unpack or x`. It runs as plain Luau does |
| `function string.starts(s, p) … end` or `string.trim2 = f` | `legacy.lua:3:10: adding string.starts to a builtin library is unsupported` |
| `table.insert = f` or `table.unpack = unpack or table.unpack` | `legacy.lua:3:1: assigning to the builtin table.insert is unsupported` |
| An addition or a replacement inside a function or branch | Converted unchanged, because it may never run |
| An addition or a replacement after the module assigns the library's name, as in `local string = {}` or `table = {}` | Converted unchanged, because it writes to the module's own table. Assigning a parameter or nested local of that name, or `utf8 = utf8 or fallback`, does not count |

A fill-in is recognised when all of this holds. It is one assignment on one line. Its target is `library.member` in dot form, for a member Luau has. The library's name is not a local, a parameter or a loop variable there, and the module has not assigned it earlier in the file or used `getfenv`, `setfenv` or `_G` in a way that could rebind it. Its value is the same `library.member`, alone or followed by `or` and one plain expression, and that much may be in parentheses. A plain expression is a name, a dotted name, a number, a string, `true`, `false`, `nil`, or a call of a name or dotted name with plain arguments.

Recognised fill-ins are guarded. Any other write to a library that conversion leaves unchanged fails when it runs against Luau's own library, with `attempt to modify a readonly table` at its line. It works if the name refers to another table by then. Keep such helpers in a local or module table, such as `local text = setmetatable({}, {__index = string})`. Conversion also leaves additions and replacements alone once the module has used `getfenv`, `setfenv` or `_G` in a way that could rebind a library's name. `_G.table = {}` does not rebind `table` for the module that runs it, so a later `table.x = 1` there raises the same error.

Conversion reads one module at a time. It cannot see that another module has replaced a library for the whole program, as in `_G.string = setmetatable({}, {__index = string})`, and it still reports `function string.trim() end` in a converted module. Make the replacement in the module that extends the library, with `string = setmetatable({}, {__index = string})` before the first addition, or keep the additions in a local table.

## Convert an in-memory Lua graph from Rust

`fino::lua_conversion::convert_graph` takes a logical entry path and a caller-owned resolver. Supply each module's source, Lua dialect, and resolved import map, including imports deferred inside functions. It returns converted modules and per-module source maps without opening files or starting a VM. Use `fino::bundle::pack_lua_graph` to serialize that graph as a source bundle. [Two-module Rust example](../../crates/fino/examples/lua_graph_bundle.rs)

<!-- sample: skip="it needs the lua-conversion feature, which CI does not build" -->

```sh
cargo run --locked -p fino --features lua-conversion --example lua_graph_bundle -- emit graph.fino
cargo run --locked -p fino --example lua_graph_bundle -- run graph.fino
```

The first command writes the bundle and prints its source maps as JSON. The second loads it in a fresh VM with conversion disabled and prints `42`. The bundle can also be loaded by calling `fino::bundle::SourceBundle::parse` and `load_module` in a Rust application.
