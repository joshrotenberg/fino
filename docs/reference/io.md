<!-- Generated from crates/fino/reference/io.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# io

Read standard input and write standard output and standard error.

```luau
local io = require("@fino/io")
```

Every function takes the script's `ctx` first. Text is a Luau string, which can hold any bytes. For files, use `@fino/fs`.

Reading stops the whole script until input arrives. Other tasks in a scope do not run during `io.read`, `io.read_line` and `io.read_all`. `task.with_timeout` limits the wait, except on Windows, where the limit counts only after the read returns. Input that a call took before its time ran out is kept, and the next read returns it first.

`print` also writes to standard output. It puts a tab between its arguments and a line ending after them. Output from `print` and from this module appears in the order of the calls.

- [`io.read`](#ioread): Waits for input and returns the next piece of it, or `nil` at the end.
- [`io.read_all`](#ioread_all): Waits for the end of the input and returns everything that has not been read yet, or an empty string when nothing is left.
- [`io.read_line`](#ioread_line): Waits for a line and returns it without its line ending, or returns `nil` at the end of the input.
- [`io.write`](#iowrite): Writes `text` to standard output as it is, without a line ending.
- [`io.write_line`](#iowrite_line): Writes `text` and a `\n` to standard output.
- [`io.write_error`](#iowrite_error): Writes `text` to standard error as it is, without a line ending.
- [`io.write_error_line`](#iowrite_error_line): Writes `text` and a `\n` to standard error.

## io.read

```luau
io.read(ctx: ByteInputContext, maxBytes: number): string?
```

Waits for input and returns the next piece of it, or `nil` at the end. The piece has at most `maxBytes` bytes and is often shorter, because the function returns what has arrived. It is not a whole line and can end in the middle of a character. `maxBytes` is a whole number from 1 to 16384, and any other value raises.

To read everything, use `io.read_all`. The functions that read share one position, so a script can use them together. This example shows each piece as it arrives.

Standard input:

```text
Ada
Grace
```

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

local part = io.read(ctx, 4)
while part ~= nil do
    print(#part)
    part = io.read(ctx, 4)
end
```

Output:

```text
4
4
2
```

## io.read_all

```luau
io.read_all(ctx: ByteInputContext, max_bytes: number?): string
```

Waits for the end of the input and returns everything that has not been read yet, or an empty string when nothing is left. The bytes are returned as they came, line endings included.

`max_bytes` is the largest input to accept, a whole number from 0. Default 16777216, which is 16 MiB. More input raises an error and is never cut off. What was read until then is lost.

Standard input:

```text
Ada
Grace
```

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

local input = io.read_all(ctx)
print(#input, string.upper(input))
```

Output:

```text
10	ADA
GRACE

```

## io.read_line

```luau
io.read_line(ctx: InputContext): string?
```

Waits for a line and returns it without its line ending, or returns `nil` at the end of the input. Both `\n` and `\r\n` end a line. An empty line gives an empty string. A last line without a line ending is returned too. A line has no size limit, so use `io.read` for input that you do not trust.

Standard input:

```text
apples 3

pears 4
```

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

local total = 0
for line in function() return io.read_line(ctx) end do
    local count = string.match(line, "%d+")
    if count ~= nil then
        total += assert(tonumber(count))
    end
end
print(total)
```

Output:

```text
7
```

## io.write

```luau
io.write(ctx: WriteContext, text: string): ()
```

Writes `text` to standard output as it is, without a line ending. The text is sent at once and not held back until the next line. Raises when `text` is not a string, so use `tostring` for numbers. Raises when the output is closed, for example when the script writes into `head` and `head` has stopped. If nothing catches that error, the script ends with status 141 and without a message.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

for step = 1, 3 do
    io.write(ctx, tostring(step) .. " ")
end
io.write(ctx, "done\n")
```

Output:

```text
1 2 3 done
```

## io.write_line

```luau
io.write_line(ctx: OutputContext, text: string): ()
```

Writes `text` and a `\n` to standard output. It takes exactly one string. Apart from the line ending it works like `io.write`.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

io.write_line(ctx, "name\tcount")
io.write_line(ctx, "pears\t" .. tostring(4))
```

Output:

```text
name	count
pears	4
```

## io.write_error

```luau
io.write_error(ctx: ErrorWriteContext, text: string): ()
```

Writes `text` to standard error as it is, without a line ending. Use it for messages and progress that must not mix with the output of the script. The text is sent at once. Raises when `text` is not a string or when standard error is closed.

Writing to standard error does not make the script fail. Its exit status stays 0 unless an error is raised or the script calls `process.exit`.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

io.write_error(ctx, "working")
for _ = 1, 3 do
    io.write_error(ctx, ".")
end
io.write_error(ctx, " ok\n")
print("result")
```

Output:

```text
result
```

Standard error:

```text
working... ok
```

## io.write_error_line

```luau
io.write_error_line(ctx: ErrorContext, text: string): ()
```

Writes `text` and a `\n` to standard error. Apart from the line ending it works like `io.write_error`.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

if argv[1] == nil then
    io.write_error_line(ctx, "warning: no name given, using world")
end
print("hello " .. (argv[1] or "world"))
```

Output:

```text
hello world
```

Standard error:

```text
warning: no name given, using world
```

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `ByteInputContext`: `ctx.io.read`, `ctx.io.read_all`
- `InputContext`: `ctx.io.read_line`
- `WriteContext`: `ctx.io.write`
- `OutputContext`: `ctx.io.write_line`
- `ErrorWriteContext`: `ctx.io.write_error`
- `ErrorContext`: `ctx.io.write_error_line`
