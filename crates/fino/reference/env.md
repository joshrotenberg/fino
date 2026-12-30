Read environment variables.

A script can read variables by name and list their names. It cannot change its own. To give a program other variables, use the `env` option of `process.run` or `process.spawn`.

## get

Returns the value of an environment variable, or `nil` when it is not set. A variable that is set to nothing gives an empty string, which counts as true in a condition. The value is always a string, so use `tonumber` for numbers. On Unix it can hold bytes that are not UTF-8.

Raises when `name` is empty, contains `=` or a zero byte, or is not UTF-8.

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

```text
8080
true
```

## names

Returns the names of all environment variables as a sorted array. It does not return their values: pass a name to `env.get` for that. The order is the byte order of the names, so capital letters come first.

Raises when a name in the environment is empty, contains `=` or is not UTF-8. A program that embeds Fino can leave this function out, and then the call raises too.

```luau
--!strict
-- fino: script
local env = require("@fino/env")
local host = require("@fino/host")
local ctx = host.arguments(...)

local names = env.names(ctx)
print(table.find(names, "PATH") ~= nil)
for _, name in names do
    if string.sub(name, 1, 7) == "MY_APP_" then
        print(name, env.get(ctx, name))
    end
end
```

```text
true
```
