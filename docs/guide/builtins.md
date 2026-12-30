# Builtins are read-only

A script cannot change Luau's builtin libraries such as `string`, `table` and `math`. To add a function to one of them, make your own table that falls back to the library.

```luau
--!strict
local text = setmetatable({}, {__index = string})

function text.trim(value: string): string
    return (string.gsub(value, "^%s*(.-)%s*$", "%1"))
end

print(text.trim("  tea  "), text.upper("milk"))
```

<!-- sample: output -->

```text
tea	MILK
```

An assignment to the library itself raises an error.

<!-- sample: name=change.luau fails=1 -->

```luau
function string.trim(value: string): string
    return value
end
```

<!-- sample: stderr -->

```text
...change.luau:1: attempt to modify a readonly table
...
hint: if the table is a builtin library such as string or table, it is read-only in Fino. Extend a table that falls back to it instead: local text = setmetatable({}, {__index = string})
```

## What each statement does

`fino` freezes Luau's builtin libraries before it loads a script, and each module binds the builtins' names when it loads. Luau can then call a builtin such as `math.floor` directly, keep its imports as constants and run top-level loops as native code. A script that tries to change a library gets an error at the assignment.

| Statement | Result |
| --- | --- |
| `math.floor = f`, `function string.trim() end`, `rawset(string, "trim", f)` or `getmetatable("").__index = t` | `attempt to modify a readonly table`. When the error ends a `fino` command, a hint that names the libraries follows |
| `local text = setmetatable({}, {__index = string})` then `function text.trim() end` | Extends the module's own table, which falls back to the library |
| `x = 5`, `math = t` or `print = f` in a module | Sets that module's own global |
| `_G.x = 5`, `rawset(_G, "x", 5)` or `_G.print = f` | Sets a global that every module reads |
| `rawget(_G, "bit32")`, `pairs(_G)` or `setmetatable(_G, mt)` | Work as in any Luau. `_G` is an ordinary table that holds the builtins, and Fino gives it no metatable |
| `_G.math = t`, `_G.type = f` or `rawset(_G, "math", t)` | Sets the name in `_G`. Modules that are already loaded keep the builtin |

Each library is a plain frozen table with no metatable, so `table.isfrozen(string)` is true and `table.clone(string)` returns an ordinary writable copy. The metatable that strings share is frozen as well, so a method call such as `("x"):upper()` always reaches the builtin. `fino check` in strict mode gives that copy the library's type and rejects a new member on it, so extend a table that falls back to the library, as in the second row.

## Replace a builtin in `_G`

A module binds the libraries `bit32`, `buffer`, `coroutine`, `debug`, `math`, `os`, `string`, `table`, `utf8` and `vector`, and the functions `assert`, `error`, `gcinfo`, `getfenv`, `getmetatable`, `ipairs`, `newproxy`, `next`, `pairs`, `pcall`, `rawequal`, `rawget`, `rawlen`, `rawset`, `select`, `setfenv`, `setmetatable`, `tonumber`, `tostring`, `type`, `typeof`, `unpack` and `xpcall` to the builtins when it loads. Its `math` and `type` then always mean the functions its direct calls run. Assigning one of these names in `_G` does not reach a module that is already loaded, including the module that makes the assignment: after `_G.math = t`, a `math.floor(1.5)` in the same file still calls the builtin. The new value is what `_G.math`, `rawget(_G, "math")` and `loadstring` chunks find. A loaded module finds it once the module calls `getfenv` or `setfenv`, or one of its functions is passed to them. A module that loads while any of these names is replaced or removed finds builtins by name as it runs, as every module did before builtins were frozen. It sees the new value, and it keeps running at that slower speed after the name is put back. Luau still evaluates a builtin call with constant arguments, such as `math.floor(1.5)`, when it compiles a module marked `--!optimize 2` or `--!native`, as it always has. To change what a builtin does, wrap it in a module and import the wrapper.

## When a module loads

A module loads when it is first required. That holds for `fino FILE`, `fino -e`, `fino test`, an app from `fino build` with or without `--bytecode`, and a published MCP tool, so a replacement made before the first `require` of a module reaches it in each of them. A tool served by `fino mcp serve` keeps one VM for all its calls. No call can change a library or the metatable of strings, and the server puts the builtins back under their names in `_G` after each call, so one call cannot replace a builtin for the next. Other globals and module state last from call to call. [CLI and embedding tests](../../crates/fino/tests/builtins.rs)
