<!-- Generated from crates/fino/reference/env.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# env

Read environment variables.

```luau
local env = require("@fino/env")
```

A script can read variables by name and list their names. It cannot change its own. To give a program other variables, use the `env` option of `process.run` or `process.spawn`.

- [`env.get`](#envget): Returns the value of an environment variable, or `nil` when it is not set.
- [`env.names`](#envnames): Returns the names of all environment variables as a sorted array.

## env.get

```luau
env.get(ctx: Context, name: string): string?
```

Returns the value of an environment variable, or `nil` when it is not set. A variable that is set to nothing gives an empty string, which counts as true in a condition. The value is always a string, so use `tonumber` for numbers. On Unix it can hold bytes that are not UTF-8.

Raises when `name` is empty, contains `=` or a zero byte, or is not UTF-8.

Example:

```luau
--!strict
-- fino: script
local env = require("@fino/env")
local host = require("@fino/host")
local ctx = host.arguments(...)

local port = tonumber(env.get(ctx, "MY_APP_PORT") or "8080")
print(port)

local path = env.get(ctx, "PATH")
print(path ~= nil and path ~= "")
```

Output:

```text
8080
true
```

## env.names

```luau
env.names(ctx: Context): {string}
```

Returns the names of all environment variables as a sorted array. It does not return their values: pass a name to `env.get` for that. The order is the byte order of the names, so capital letters come first.

Raises when a name in the environment is empty, contains `=` or is not UTF-8. A program that embeds Fino can leave this function out, and then the call raises too.

Example:

```luau
--!strict
-- fino: script
local env = require("@fino/env")
local host = require("@fino/host")
local ctx = host.arguments(...)

local names = env.names(ctx)
print(#names > 0)
for _, name in names do
    if string.sub(name, 1, 7) == "MY_APP_" then
        print(name, env.get(ctx, name))
    end
end
```

Output:

```text
true
```

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `Context`: `ctx.env.get`, `ctx.env.names`
