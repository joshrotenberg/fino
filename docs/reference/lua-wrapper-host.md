<!-- Generated from crates/fino/reference/lua-wrapper-host.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# lua-wrapper-host

Runs Lua 5.4 libraries that were converted with `fino convert` and expect luv, dkjson and POSIX standard input. It supports the converted agent wrappers in the Fino repository. New scripts should use `@fino/process`, `@fino/json` and `@fino/io`.

```luau
local lua_wrapper_host = require("@fino/lua-wrapper-host")
```

## lua_wrapper_host.scope

```luau
lua_wrapper_host.scope(
    ctx: task.Context,
    settings: Settings,
    body: (task.Scope) -> (),
): "completed" | "cancelled"
```

## lua_wrapper_host.luv

```luau
lua_wrapper_host.luv -- the declaration states no type
```

## lua_wrapper_host.stdin

```luau
lua_wrapper_host.stdin -- the declaration states no type
```

## lua_wrapper_host.dkjson

```luau
lua_wrapper_host.dkjson -- the declaration states no type
```

## Types

### type Settings

```luau
type Settings = {
    read cwd: string,
    read environment: {[string]: string}?,
    read spawn: (task.Scope, string, {string}, SpawnOptions) -> process.LivePipes,
}
```

### type SpawnOptions

```luau
type SpawnOptions = {read cwd: string?, read env: {[string]: string}}
```
