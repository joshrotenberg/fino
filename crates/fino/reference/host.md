Give a script typed access to its context and command-line arguments.

Fino passes two values to a script: a context and an array of arguments. The context, `ctx`, holds the access to files, processes, the network and everything else outside the script. Functions that need it take it as their first argument. `host.arguments(...)` gives both values their types, so that `fino check` can check their use.

A script file starts in one of two ways:

- With the line `-- fino: script`. Only blank lines and lines that start with `--!`, such as `--!strict`, may come before it. Any other line above it, a comment included, turns the file into a module.
- With `#!/usr/bin/env fino`, or another `#!` line, as the very first line. Such a script also prints the first value that it returns, unless that is `nil`. `fino -e CODE` works in the same way.

Fino runs any other file as a module: `...` is empty, `ctx` is `nil`, and the first module function that gets it raises an error such as `fs.read: the first argument must be the script context (ctx), got nil`. `fino check` does not report a missing or misplaced line.

Files that a script loads with `require` do not get the two values. Pass `ctx` to their functions, with the type `host.Context`.

A file can export functions instead of using the comment. `fino FILE` calls the exported function `main` with the context and the arguments: `return {main = function(ctx: host.Context, argv: host.Args) ... end}`.

A script ends with one of these exit statuses:

- 0 when it reaches its end or returns. A returned value does not change the status, and only a script with a `#!` line prints it.
- 1 when it raises an error that nothing catches. The message and a stack trace go to standard error.
- 130 when it is interrupted with Ctrl-C on Unix.
- 141, without a message, when it does not catch the error of a write to a standard output that nothing reads any more, as in `fino FILE | head`.
- The status that it passes to `process.exit(ctx, status, message)`, which can also print a message without a stack trace. [`process`](process.md) describes it. There is no `os.exit`.

## arguments

Returns the context and the arguments it was given, unchanged. Call it once at the top of the script with `...`.

`argv` is an array of strings in the order of the command line. The first argument after the script's name is `argv[1]`, and `#argv` is their number. The name of the script is not included. Fino does not interpret the arguments of a script: `--count 2` arrives as the two strings `"--count"` and `"2"`. Use `tonumber` for numbers. A missing argument is `nil`.

```luau args="Ada 3"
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

```text
hello Ada
hello Ada
hello Ada
```

A loop is enough to read options:

```luau args="--count 2 notes.txt --verbose"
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

```text
2	true	notes.txt
```

A function of your own takes the context with the type `host.Context`:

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

```text
saved note.txt
```
