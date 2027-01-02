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
| 2 | `fino test` selected no test, or its arguments are wrong. Scripts also use 2 for wrong arguments. |
| 130 | You pressed Ctrl-C (Unix). |
| 141 | The program that reads standard output [stopped first](#output-into-a-program-that-stops-early). |
| 143 | Another program ended Fino with `SIGTERM`, as `kill` does (Unix). |
| Another number | The script chose it with [`process.exit`](#exit-with-a-status). |

Ctrl-C and `SIGTERM` release what the script's task scopes own first, such as temporary directories and child programs. A script can catch the interruption from the first Ctrl-C and go on. A second Ctrl-C, like `SIGTERM`, is raised at the script's next call, loop step or return, once a native call that it is in returns or checks for an interruption, and again at each later one, so `pcall` does not keep the script going. A SIGINT less than 100 ms after the first is the same Ctrl-C sent twice, as `timeout -s INT` sends it. A native call that never returns is not ended by either. A second `SIGTERM` a second or more later ends Fino at once, also then.

After Ctrl-C the status is 130, also when the script caught the interruption and then returned or raised an error of its own. That error is still printed, except by `fino test` and `fino tasks watch`. A status from an earlier `process.exit` stays.

Return early to end with 0, and raise an error to end with 1. A shell sees the difference.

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

## Exit with a status

`process.exit(ctx, status, message)` ends the script with a status from 0 to 255. It writes the message to standard error without a traceback. Use it for a failure that you expect, such as a wrong argument. The message is optional. [Reference](../reference/process.md#processexit)

<!-- sample: file=stars.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local function count(text: string?): number
    return tonumber(text) or process.exit(ctx, 2, "usage: fino stars.luau COUNT")
end
print(string.rep("*", count(argv[1])))
```

```sh
fino stars.luau 5
fino stars.luau || echo "status $?"
```

<!-- sample: output -->

```text
*****
status 2
```

<!-- sample: stderr -->

```text
usage: fino stars.luau COUNT
```

Things to know:

- `pcall` does not stop an exit. The function that caught it ends at its next call, loop step or return, so code that cleans up after a `pcall` does not run.
- Task scopes close first. Their programs, connections and temporary files are released, and open SQLite transactions roll back. Put resources in a [task scope](concurrency.md) to release them on every path. A clean-up that fails during an exit is not reported.
- A message gets a newline if it does not end in one. A status that is not an integer from 0 to 255, or a message that is not a string, raises an ordinary error.
- `fino check` does not treat a bare call as the end of a branch. [Exit in the middle of a script](#exit-in-the-middle-of-a-script) shows what to write when the code after it depends on that.
- In the `-i` prompt, an exit ends Fino. `fino repl --stdio` reports it as an error and keeps the session. A tool that `fino mcp serve` runs cannot exit. The call fails and the server continues.

An exit also has rules in [project tasks](tasks.md#end-a-task-early), in [tests](testing.md#test-code-that-exits) and in [Rust hosts](embedding.md#receive-an-exit). [CLI and embedding tests](../../crates/fino/tests/script_exit.rs)

## Exit in the middle of a script

After `if count == nil then process.exit(...) end`, the checker still counts `count` as a possible `nil`. Two forms avoid that. Use `value or process.exit(...)` for a missing value. For any other test, put `error("unreachable")` after the exit. It never runs, and it tells the checker that the branch ends.

<!-- sample: file=bars.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local label = argv[2] or process.exit(ctx, 2, "usage: fino bars.luau COUNT LABEL")
local count = tonumber(argv[1])
if count == nil or count < 1 then
    process.exit(ctx, 2, `{argv[1]} is not a count`)
    error("unreachable")
end
print(label, string.rep("#", count))
```

```sh
fino bars.luau 3 tea
fino bars.luau x tea || echo "status $?"
fino bars.luau || echo "status $?"
```

<!-- sample: output -->

```text
tea	###
status 2
status 2
```

<!-- sample: stderr -->

```text
x is not a count
usage: fino bars.luau COUNT LABEL
```

`return process.exit(...)` works when the script runs, and it passes the check in a function whose written return type is one value, such as `: number`. In the main body of a script and in other functions, the check can reject it. The message is one of these:

- `Expected this to be '()', but got 'never'`, or the same with other types in place of `()`.
- `Expected this to be unreachable, but got 'string'`, with the type of a later `return`. It points at that `return`, not at the exit.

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

`pcall(f, ...)` calls `f` and returns `true` and the results, or `false` and the error. The text of a caught error is its message, without the `runtime error:` prefix and the traceback.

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
    print(`using the defaults: {result}`)
end
```

<!-- sample: output -->

```text
using the defaults: fs.read "settings.txt": No such file or directory (os error 2)
```

Errors from Fino's own functions are values whose `typeof` is `error`, not strings. `print` and string interpolation show their text. Call `tostring(err)` before you use one with a string function or `..`.

To pass a caught error on, raise the same value with `error(err, 0)`. If nothing catches it, Fino prints it with its traceback.

To print the traceback of an error that you handle, use `xpcall`:

```luau
--!strict
local json = require("@fino/json")

local function load_settings()
    return json.decode("{")
end

xpcall(load_settings, function(err: any)
    print(tostring(err) .. "\n" .. debug.traceback())
end)
```

For an error inside `task.scope` or `task.with_timeout`, put the `xpcall` inside the body. The calls of the body are gone when the function returns.

A message can have several lines. Lines at the end of a native error's message that have the form of a stack traceback are removed, even when they come from the output of another program. [Tests](../../crates/fino/tests/caught_errors.rs)

`fino check` can reject `pcall(f, ...)` when `f` has optional parameters that you leave out. Put the call in a function instead: `pcall(function() return process.run(ctx, argv) end)`.

When you only want to know whether a file exists, `fs.metadata(ctx, path)` returns `nil` for a missing path and needs no `pcall`.

## Report several problems and then fail

Write problems to standard error as you find them, and exit with status 1 at the end.

<!-- sample: file=lint-names.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local problems = 0
for _, name in argv do
    if string.find(name, " ", 1, true) then
        io.write_error_line(ctx, `{name}: the name has a space`)
        problems += 1
    end
end
if problems > 0 then
    process.exit(ctx, 1, `{problems} of {#argv} names are not valid`)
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
2 of 3 names are not valid
```

## Output into a program that stops early

`head` and some other programs end before they have read everything. The next `io.write` or `io.write_line` in the script then raises an error. If nothing catches it, the script ends without a message and with status 141, which is what a shell reports for a Unix tool in the same place. Fino uses this status on every system. The shell gives the status of `head` for the whole pipeline, unless `pipefail` is set.

<!-- sample: fails=141 -->

```sh
fino -e 'for n = 1, 100000 do print("line", n) end' | head -n 2
```

<!-- sample: output -->

```text
line	1
line	2
```

- Scopes end as they do after any other error: they stop their child processes and remove their temporary directories. If that clean-up fails, the script prints the message of both failures and ends with status 1.
- `pcall` catches the error. Raise the same value again with `error(err, 0)` to end quietly after your own clean-up. An error with a new text is an ordinary failure with status 1.
- `print` in a script file, a project task or an executable ignores a closed output, and the script goes on. With `fino -e`, in a run that opens the [prompt](repl.md) and in a file with a `#!` line that is not a project task, `print` raises the error too.
- The output of Fino's own commands ends in the same way, as in `fino doc | head`.

An error from any other closed pipe, such as the input of a child process, is an ordinary error.

## Failed commands and HTTP statuses are not errors

A program that exits with a status other than 0, and an HTTP response such as 404, are normal results. Check `result.success` and `response.status` yourself. [Run commands](commands.md#check-whether-it-worked) · [HTTP](http.md#fetch-a-url)
