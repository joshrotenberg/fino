# Arguments, input and output

A script gets its arguments, environment variables and input through `ctx` and `argv`. [Your first script](first-script.md) explains the lines at the top of each example.

## Read positional arguments

`argv` is an array of strings. A missing argument is `nil`. Check the arguments first and stop with a usage line when they are wrong.

<!-- sample: file=repeat.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local usage = "usage: fino repeat.luau TEXT COUNT"
local text = argv[1] or error(usage, 0)
local count = tonumber(argv[2]) or error(usage, 0)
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

Arguments are always strings. `tonumber` returns `nil` for text that is not a number, so `or error(...)` covers a missing and a malformed value.

<!-- sample: fails=1 -->

```sh
fino repeat.luau tea many
```

<!-- sample: stderr -->

```text
runtime error: usage: fino repeat.luau TEXT COUNT
stack traceback:
...
```

## Parse flags

Fino has no flag parser, and it passes every argument after the script name through as written, `--help` included. A loop handles the common cases.

<!-- sample: file=search.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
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
        limit = tonumber(argv[index]) or error("--limit needs a number\n" .. usage, 0)
    elseif string.sub(argument, 1, 2) == "--" then
        error(`unknown option {argument}\n{usage}`, 0)
    else
        table.insert(words, argument)
    end
    index += 1
end
if #words ~= 1 then
    error(usage, 0)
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

A plain `return` ends the script early with exit status 0. [Larger example](../../crates/fino/examples/cookbook/flags.luau)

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

## Environment and output in detail

`@fino/env` looks up a variable through `ctx.env`. An absent variable returns `nil` and a defined empty variable returns `""`. Names must be UTF-8. On Unix, values preserve the original bytes. On Windows, values use Rust’s OS-string encoding, and a console stream requires valid UTF-8.

```luau
local env = require("@fino/env")
local io = require("@fino/io")

return {main = function(ctx)
    io.write_line(ctx, env.get(ctx, "FINO_GREETING") or "hello")
end}
```

`io.write_line` and `io.write_error_line` write to stdout and stderr respectively and append a newline. `io.write` writes exactly the supplied bytes to stdout. The CLI provider flushes the stream and reports failures to the script. Embedders can supply matching tables or opt in to `fino::environment` and `fino::standard_io`. The contracts live in `@fino/env-types` and `@fino/io-types`. [Provider contract](../../crates/fino/stdlib/io-types.luau) · [Embedded checks](../../crates/fino/tests/environment_io.rs)

## Input in detail

`io.read_line` returns the next input line as bytes in a Luau string. It removes LF or CRLF, preserves an empty line as `""`, and returns `nil` at EOF. The last line can end without a newline.

```luau
local io = require("@fino/io")

return {main = function(ctx)
    local line = io.read_line(ctx)
    if line ~= nil then
        io.write_line(ctx, line)
    end
end}
```

For a binary pipe, `io.read(ctx, maxBytes)` returns a nonempty string of at most `maxBytes` or `nil` on EOF. Pass an integer from 1 through 16,384. A short read can return as soon as bytes arrive, while the writer is still open. CR, LF, NUL and invalid UTF-8 are preserved. A terminal's configured line discipline still applies. Byte reads, line reads and piped REPL commands consume the same buffered input. An embedding host that grants binary input supplies `ctx.io.read(maxBytes)` with these semantics. [Binary copy example](../../crates/fino/examples/stdio-bytes.luau) · [Runtime comparison](../runtime-compatibility.md#terminal-input)

A piped REPL and its scripts take turns reading the same stream. In a terminal, the script reads from stdin during evaluation, and the editor handles commands when control returns to the prompt. On Unix, Ctrl-C interrupts a waiting read and leaves a live REPL usable. On Unix, a script read from a terminal reopens the stdin device for interruptible reads, so the device must be accessible to the runner. An embedded host supplies `ctx.io.read_line` to choose the input source. [Input contract](../../crates/fino/stdlib/io-types.luau) · [CLI and embedding tests](../../crates/fino/tests/input.rs)
