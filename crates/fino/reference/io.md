Read standard input and write standard output and standard error.

Every function takes the script's `ctx` first. Text is a Luau string, which can hold any bytes. For files, use `@fino/fs`.

Reading stops the whole script until input arrives. Other tasks in a scope do not run during `io.read`, `io.read_line` and `io.read_all`. `task.with_timeout` limits the wait, except on Windows, where the limit counts only after the read returns. Input that a call took before its time ran out is kept, and the next read returns it first.

`print` also writes to standard output. It puts a tab between its arguments and a line ending after them. Output from `print` and from this module appears in the order of the calls.

## read

Waits for input and returns the next piece of it, or `nil` at the end. The piece has at most `maxBytes` bytes and is often shorter, because the function returns what has arrived. It is not a whole line and can end in the middle of a character. `maxBytes` is a whole number from 1 to 16384, and any other value raises.

To read everything, use `io.read_all`. The functions that read share one position, so a script can use them together. This example shows each piece as it arrives.

```text stdin
Ada
Grace
```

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

```text
4
4
2
```

## read_all

Waits for the end of the input and returns everything that has not been read yet, or an empty string when nothing is left. The bytes are returned as they came, line endings included.

`max_bytes` is the largest input to accept, a whole number from 0. Default 16777216, which is 16 MiB. More input raises an error and is never cut off. What was read until then is lost.

```text stdin
Ada
Grace
```

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

local input = io.read_all(ctx)
print(#input, string.upper(input))
```

```text
10	ADA
GRACE

```

## read_line

Waits for a line and returns it without its line ending, or returns `nil` at the end of the input. Both `\n` and `\r\n` end a line. An empty line gives an empty string. A last line without a line ending is returned too. A line has no size limit, so use `io.read` for input that you do not trust.

```text stdin
apples 3

pears 4
```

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

```text
7
```

## write

Writes `text` to standard output as it is, without a line ending. The text is sent at once and not held back until the next line. Raises when `text` is not a string, so use `tostring` for numbers. Raises when the output is closed, for example when the script writes into `head` and `head` has stopped. If nothing catches that error, the script ends with status 141 and without a message.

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

```text
1 2 3 done
```

## write_line

Writes `text` and a `\n` to standard output. It takes exactly one string. Apart from the line ending it works like `io.write`.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

io.write_line(ctx, "name\tcount")
io.write_line(ctx, "pears\t" .. tostring(4))
```

```text
name	count
pears	4
```

## write_error

Writes `text` to standard error as it is, without a line ending. Use it for messages and progress that must not mix with the output of the script. The text is sent at once. Raises when `text` is not a string or when standard error is closed.

Writing to standard error does not make the script fail. Its exit status stays 0 unless an error is raised or the script calls `process.exit`.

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

```text
result
```

```text stderr
working... ok
```

## write_error_line

Writes `text` and a `\n` to standard error. Apart from the line ending it works like `io.write_error`.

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

```text
hello world
```

```text stderr
warning: no name given, using world
```
