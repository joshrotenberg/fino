<!-- Generated from crates/fino/reference/host.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# host

Give a script typed access to its context and command-line arguments.

```luau
local host = require("@fino/host")
```

Fino passes two values to a script: a context and an array of arguments. The context, `ctx`, holds the access to files, processes, the network and everything else outside the script. Functions that need it take it as their first argument. `host.arguments(...)` gives both values their types, so that `fino check` can check their use.

The `.luau` file that `fino FILE` runs is a script and gets the two values. So does the file of a project task and the entry file of an executable. No special line is needed. `local ctx, argv = ...` works too, and both values then have the type `any`.

Two optional first lines change what a script may return. Without them it returns nothing, `nil` or a table with a `main` function:

- With the line `-- fino: script`, the script can return any value, and no other file can load it with `require`. `fino task FILE NAME` refuses it as well. Only a `#!` line, blank lines and lines that start with `--!`, such as `--!strict`, may come before it. After any other line it has no effect.
- With `#!/usr/bin/env fino`, or another `#!` line, as the very first line, the same applies: any return value, no `require` and no `fino task FILE NAME`. A direct run prints the first one, unless that is `nil`. `fino -e CODE` works in the same way.

Files that a script loads with `require`, and every `.lua` file, are modules. Their `...` is empty, so `ctx` is `nil`, and the first module function that gets it raises an error such as `fs.read: the first argument must be the script context (ctx), got nil`. `fino check` does not report this. Pass `ctx` to the functions of a module, with the type `host.Context`.

A file can also export functions. `fino FILE` calls the exported function `main` with the context and the arguments: `return {main = function(ctx: host.Context, argv: host.Args) ... end}`.

A script ends with one of these exit statuses:

- 0 when it reaches its end or returns. A returned value does not change the status, and only a script with a `#!` line prints it.
- 1 when it raises an error that nothing catches. The message and a stack trace go to standard error.
- 130 after Ctrl-C on Unix, also when the script caught the interruption and then returned or raised an error.
- 141, without a message, when it does not catch the error of a write to a standard output that nothing reads any more, as in `fino FILE | head`.
- The status that it passes to `process.exit(ctx, status, message)`, which can also print a message without a stack trace. [`process`](process.md) describes it. There is no `os.exit`.

- [`host.arguments`](#hostarguments): Returns the context and the arguments it was given, unchanged.

## host.arguments

```luau
host.arguments(ctx: Context, argv: {string}): (Context, {string})
```

Returns the context and the arguments it was given, unchanged. Call it once at the top of the script with `...`.

`argv` is an array of strings in the order of the command line. The first argument after the script's name is `argv[1]`, and `#argv` is their number. The name of the script is not included. Fino does not interpret the arguments of a script: `--count 2` arrives as the two strings `"--count"` and `"2"`. Use `tonumber` for numbers. A missing argument is `nil`.

Example (run with the arguments `Ada 3`):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

local name = argv[1] or "world"
local times = tonumber(argv[2] or "1")
if times == nil then
    error("the second argument must be a number", 0)
end
for _ = 1, times do
    io.write_line(ctx, "hello " .. name)
end
```

Output:

```text
hello Ada
hello Ada
hello Ada
```

A loop is enough to read options:

Example (run with the arguments `--count 2 notes.txt --verbose`):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local _ctx, argv = host.arguments(...)

local count = 1
local verbose = false
local files: {string} = {}
local index = 1
while index <= #argv do
    local argument = argv[index]
    if argument == "--count" then
        index += 1
        count = assert(tonumber(argv[index] or ""), "--count needs a number")
    elseif argument == "--verbose" then
        verbose = true
    else
        table.insert(files, argument)
    end
    index += 1
end
print(count, verbose, table.concat(files, " "))
```

Output:

```text
2	true	notes.txt
```

A function of your own takes the context with the type `host.Context`:

Example:

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

local function save(context: host.Context, name: string, text: string)
    fs.write(context, name, text)
    print("saved " .. name)
end

save(ctx, "note.txt", "hello")
```

Output:

```text
saved note.txt
```

## Short type names

The signatures on this page write these types out in full.

- `host.Args` = `{string}`

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `Context`: `ctx.env.get`, `ctx.env.names`, `ctx.fs.read`, `ctx.fs.read_bounded`, `ctx.fs.write`, `ctx.fs.write_new`, `ctx.fs.remove_file`, `ctx.fs.symlink`, `ctx.fs.read_link`, `ctx.fs.hard_link`, `ctx.fs.copy_file`, `ctx.fs.copy_dir`, `ctx.fs.move_file`, `ctx.fs.mkdir`, `ctx.fs.rmdir`, `ctx.fs.metadata`, `ctx.fs.list`, `ctx.fs.glob`, `ctx.fs.watch`, `ctx.fs.temp_dir`, `ctx.fs.temp_file`, `ctx.http.request`, `ctx.http.listen`, `ctx.http.websocket`, `ctx.http.listen_websocket`, `ctx.io.read`, `ctx.io.read_line`, `ctx.io.write_line`, `ctx.io.write`, `ctx.io.write_error_line`, `ctx.io.write_error`, `ctx.path.join`, `ctx.path.normalize`, `ctx.path.basename`, `ctx.path.dirname`, `ctx.process.run`, `ctx.process.spawn`, `ctx.process.pipeline`, `ctx.process.spawn_pty`, `ctx.process.exit`, `ctx.process.id`, `ctx.process.parent_id`, `ctx.process.alive`, `ctx.sqlite.with_open`, `ctx.sqlite.with_snapshot`, `ctx.sqlite.with_read_only`, `ctx.sqlite.with_owned_file`, `ctx.sqlite.failure`, `ctx.task.now`, `ctx.task.wait_until`, `ctx.task.with_resources`, `ctx.task.with_timeout`, `ctx.task.events`, `ctx.tcp.connect`, `ctx.tcp.listen`
