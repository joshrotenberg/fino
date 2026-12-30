# Errors and exit status

When something fails, a Fino function raises an error. A script that does not catch it stops there. That is often what you want: the script fails with a message and nothing after the failed line runs.

## What an uncaught error does

<!-- sample: file=backup.luau -->

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

print("starting")
fs.copy_file(ctx, "notes.txt", "notes.bak", {overwrite = true})
print("copied")
```

<!-- sample: fails=1 -->

```sh
fino backup.luau
```

Standard output has the lines printed before the error.

<!-- sample: output -->

```text
starting
```

The error goes to standard error with a stack traceback, and the exit status is 1.

<!-- sample: stderr -->

```text
runtime error: fs.copy_file "notes.txt" to "notes.bak": No such file or directory (os error 2)
stack traceback:
...
```

The traceback lists the calls that led to the error, innermost first. The last lines name your own file and line number.

## Exit statuses

| Status | Meaning |
| --- | --- |
| 0 | The script finished. |
| 1 | An error was not caught, the script could not start, or `fino check` found an error. |
| 2 | `fino test` selected no test, or its arguments are wrong. |
| 130 | You pressed Ctrl-C (Unix). |

A script cannot choose another status. There is no `os.exit`. Return early to end with 0, and raise an error to end with 1. A shell sees the difference.

```sh
if fino backup.luau 2> /dev/null; then
    echo "backup done"
else
    echo "backup failed"
fi
```

<!-- sample: output -->

```text
starting
backup failed
```

## Raise an error

`error(message)` adds the file name and line to the message. `error(message, 0)` leaves the message as it is, which suits messages for the person who runs the script. `assert(value, message)` raises when `value` is `nil` or `false` and returns it otherwise. It adds the file name and line too.

<!-- sample: name=port.luau -->

```luau
--!strict
local function parse_port(text: string): number
    local port = assert(tonumber(text), "the port is not a number")
    if port < 1 or port > 65535 then
        error(`port {port} is out of range`, 0)
    end
    return port
end

print(parse_port("8080"))
print(pcall(parse_port, "http"))
print(pcall(parse_port, "70000"))
```

<!-- sample: output -->

```text
8080
false	/home/ada/demo/port.luau:3: the port is not a number
false	port 70000 is out of range
```

## Catch an error

`pcall(f, ...)` calls `f` and returns `true` and the results, or `false` and the error. Errors from Fino's own functions are not strings, so convert them with `tostring`. The first line has the message and the rest is the traceback.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

local ok, result = pcall(fs.read, ctx, "settings.txt")
if ok then
    print(result)
else
    local message = string.split(tostring(result), "\n")[1]
    print("using the defaults: " .. message)
end
```

<!-- sample: output -->

```text
using the defaults: runtime error: fs.read "settings.txt": No such file or directory (os error 2)
```

`fino check` can reject `pcall(f, ...)` when `f` has optional parameters that you leave out. Put the call in a function instead: `pcall(function() return process.run(ctx, argv) end)`.

When you only want to know whether a file exists, `fs.metadata(ctx, path)` returns `nil` for a missing path and needs no `pcall`.

## Report several problems and then fail

Write problems to standard error as you find them, and raise one error at the end so that the exit status is 1.

<!-- sample: file=lint-names.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

local problems = 0
for _, name in argv do
    if string.find(name, " ", 1, true) then
        io.write_error_line(ctx, `{name}: the name has a space`)
        problems += 1
    end
end
if problems > 0 then
    error(`{problems} of {#argv} names are not valid`, 0)
end
```

<!-- sample: fails=1 -->

```sh
fino lint-names.luau "a b" c "d e"
```

<!-- sample: stderr -->

```text
a b: the name has a space
d e: the name has a space
runtime error: 2 of 3 names are not valid
stack traceback:
...
```

## Failed commands and HTTP statuses are not errors

A program that exits with a status other than 0, and an HTTP response such as 404, are normal results. Check `result.success` and `response.status` yourself. [Run commands](commands.md#check-whether-it-worked) · [HTTP](http.md#fetch-a-url)
