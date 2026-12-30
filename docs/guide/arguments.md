# Arguments, environment, input and output

A script gets its arguments, environment variables and input through `ctx` and `argv`. [Your first script](first-script.md) explains the lines at the top of each example.

Every function, option and limit: [`host`](../reference/host.md), [`env`](../reference/env.md) and [`io`](../reference/io.md) in the module reference.

## Read positional arguments

`argv` is an array of strings. A missing argument is `nil`. Check the arguments first. When they are wrong, `process.exit` prints a usage line and ends the script with status 2.

<!-- sample: file=repeat.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local usage = "usage: fino repeat.luau TEXT COUNT"
local text = argv[1] or process.exit(ctx, 2, usage)
local count = tonumber(argv[2]) or process.exit(ctx, 2, usage)
for _ = 1, count do
    print(text)
end
```

```sh
fino repeat.luau tea 2
```

<!-- sample: output -->

```text
tea
tea
```

Arguments are always strings. `tonumber` returns `nil` for text that is not a number, so `or process.exit(...)` covers a missing and a malformed value.

<!-- sample: fails=2 -->

```sh
fino repeat.luau tea many
```

<!-- sample: stderr -->

```text
usage: fino repeat.luau TEXT COUNT
```

## Parse flags

Fino has no flag parser, and it passes every argument after the script name through as written, `--help` included. A loop handles the common cases.

<!-- sample: file=search.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local usage = "usage: fino search.luau [--ignore-case] [--limit N] TEXT"
local ignore_case = false
local limit = 10
local words: {string} = {}

local index = 1
while index <= #argv do
    local argument = argv[index]
    if argument == "--help" then
        print(usage)
        return
    elseif argument == "--ignore-case" then
        ignore_case = true
    elseif argument == "--limit" then
        index += 1
        limit = tonumber(argv[index]) or process.exit(ctx, 2, "--limit needs a number\n" .. usage)
    elseif string.sub(argument, 1, 2) == "--" then
        process.exit(ctx, 2, `unknown option {argument}\n{usage}`)
    else
        table.insert(words, argument)
    end
    index += 1
end
if #words ~= 1 then
    process.exit(ctx, 2, usage)
end
print(words[1], ignore_case, limit)
```

```sh
fino search.luau --limit 3 --ignore-case tea
fino search.luau --help
```

<!-- sample: output -->

```text
tea	true	3
usage: fino search.luau [--ignore-case] [--limit N] TEXT
```

A plain `return` ends the script early with exit status 0. [Exit with a status](errors.md#exit-with-a-status) [Larger example](../../crates/fino/examples/cookbook/flags.luau)

## Read environment variables

`env.get(ctx, name)` returns the value as a string, or `nil` when the variable is not set.

<!-- sample: file=port.luau -->

```luau
--!strict
-- fino: script
local env = require("@fino/env")
local host = require("@fino/host")
local ctx = host.arguments(...)

local port = tonumber(env.get(ctx, "PORT") or "8080")
print(port)
```

```sh
fino port.luau
PORT=9000 fino port.luau
```

<!-- sample: output -->

```text
8080
9000
```

## Read standard input

`io.read_line` returns the next line, or `nil` at the end. This script numbers the lines that are piped into it.

<!-- sample: file=number.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

local number = 0
while true do
    local line = io.read_line(ctx)
    if line == nil then
        break
    end
    number += 1
    print(number, line)
end
```

```sh
printf 'first\nsecond\n' | fino number.luau
```

<!-- sample: output -->

```text
1	first
2	second
```

To ask the person at the terminal a question, write it without a newline and read one line.

<!-- sample: file=ask.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

io.write(ctx, "Delete the drafts? [y/N] ")
if io.read_line(ctx) == "y" then
    print("deleting")
else
    print("keeping them")
end
```

```sh
echo y | fino ask.luau
```

<!-- sample: output -->

```text
Delete the drafts? [y/N] deleting
```

`io.read(ctx, 16384)` returns the next piece of input as raw bytes. Use it when you want all input at once, for example for a JSON document.

<!-- sample: file=stdin-size.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

local function read_all(): string
    local parts: {string} = {}
    while true do
        local part = io.read(ctx, 16384)
        if part == nil then
            return table.concat(parts)
        end
        table.insert(parts, part)
    end
end

print(#read_all())
```

```sh
printf '{"a":1}' | fino stdin-size.luau
```

<!-- sample: output -->

```text
7
```

A program that the script starts does not get this input by itself. [Pass standard input on](commands.md#pass-standard-input-on)

## Write output

`print` writes its arguments to standard output with tabs between them. `io.write_line` writes one string and a newline, `io.write` writes a string without a newline, and `io.write_error_line` writes to standard error. Send progress and warnings to standard error, so that a pipe receives only the result.

<!-- sample: file=streams.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

io.write_error_line(ctx, "working...")
io.write(ctx, "a")
io.write_line(ctx, "b")
```

```sh
fino streams.luau 2> progress.txt
cat progress.txt
```

<!-- sample: output -->

```text
ab
working...
```

[Environment, input and output in detail](input-output-details.md)
