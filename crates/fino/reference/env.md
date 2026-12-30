Read environment variables.

A script can read variables by name. It cannot list them and cannot change its own. To give a program other variables, use the `env` option of `process.run` or `process.spawn`.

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
