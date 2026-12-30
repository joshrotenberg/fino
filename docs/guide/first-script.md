# Your first script

This page builds one small script step by step. You need [`fino` on your `PATH`](install.md) and an empty directory.

## Print a line

Save this as `hello.luau`.

<!-- sample: file=hello.luau -->

```luau
print("hello")
```

```sh
fino hello.luau
```

<!-- sample: output -->

```text
hello
```

For a one-line experiment you do not need a file.

```sh
fino -e 'return 2 * 21'
```

<!-- sample: output -->

```text
42
```

## Read an argument

A script that reads arguments, files or the network starts with the same few lines. Save this as `greet.luau`.

<!-- sample: file=greet.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local _ctx, argv = host.arguments(...)

local name = argv[1] or "world"
print("hello, " .. name)
```

```sh
fino greet.luau
fino greet.luau Ada
```

<!-- sample: output -->

```text
hello, world
hello, Ada
```

What the first lines do:

- `--!strict` turns on full type checking for `fino check`.
- `-- fino: script` marks the file as a script that receives values from Fino. Without the marker the script still runs, but `...` is empty. Keep it above other comments, or it has no effect. [Scripts and modules](scripts.md) has the exact rule.
- `require` loads a module. Names that start with `@fino/` are part of the binary.
- `host.arguments(...)` returns two values. `argv` is the list of arguments, and `argv[1]` is the first one, because Luau counts from 1. The other value is the context: the script's access to files, processes, the network and the terminal. This script does not use it, and the underscore in `_ctx` tells `fino check` so. Other scripts call it `ctx`.

Pass `ctx` as the first argument to every standard library function that touches the outside world, such as `fs.read(ctx, path)`. Functions that only compute, such as `json.decode(text)`, do not take it.

## Use a file

This version keeps a guest list. It reads the list when the file exists, adds a name and writes the list back. Save it as `guests.luau`.

<!-- sample: file=guests.luau -->

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local name = argv[1] or process.exit(ctx, 2, "usage: fino guests.luau NAME")

local guests: {string} = {}
if fs.metadata(ctx, "guests.txt") ~= nil then
    guests = fs.read_lines(ctx, "guests.txt")
end
table.insert(guests, name)
fs.write(ctx, "guests.txt", table.concat(guests, "\n") .. "\n")
print(`{#guests} guests, last: {name}`)
```

```sh
fino guests.luau Ada
fino guests.luau Grace
cat guests.txt
```

<!-- sample: output -->

```text
1 guests, last: Ada
2 guests, last: Grace
Ada
Grace
```

The last line uses string interpolation: in a string between backticks, `{...}` is replaced by the value of the expression.

This script reads the whole file and writes it back, which is fine while one person runs it. If two runs overlap, one name can be lost. [Add to a file from several runs](files.md#add-to-a-file-from-several-runs)

## See what a failure looks like

Run the script without a name.

<!-- sample: fails=2 -->

```sh
fino guests.luau
```

`process.exit` prints its message to standard error and ends the script with status 2.

<!-- sample: stderr -->

```text
usage: fino guests.luau NAME
```

A failure that the script does not expect is an error. Here `guests.txt` is a directory.

```sh
rm guests.txt
mkdir guests.txt
```

<!-- sample: fails=1 -->

```sh
fino guests.luau Ada
```

Fino prints the error with a list of the calls that led to it, and exits with status 1.

<!-- sample: stderr -->

```text
runtime error: fs.read "guests.txt": Is a directory (os error 21)
stack traceback:
...
```

[Errors and exit status](errors.md) explains how to catch errors.

## Check the types

`fino check` finds mistakes without running the script. Save this as `mistake.luau`. It adds a number to a table.

<!-- sample: file=mistake.luau check=1 -->

```luau
--!strict
local prices = {4, 7}
local total: number = prices + 1
print(total)
```

<!-- sample: fails=1 -->

```sh
fino check mistake.luau
```

The message names the file, the line and the column. A script without mistakes prints nothing and exits with status 0. [Check a script](checking.md)

<!-- sample: stderr -->

```text
mistake.luau:3:23: TypeError: Operator '+' could not be applied to operands of types prices and number; there is no corresponding overload for __add
local total: number = prices + 1
                      ^
```

## A little Luau

The rest of this book assumes these basics. The [Luau documentation](https://luau.org/syntax) covers the whole language.

```luau
--!strict
-- A comment. Declare each variable with `local`.
local count = 3
local label: string = "tea" -- A type after the colon is optional.

-- A table is an array, a dictionary or a record.
local colors = {"red", "green"}
table.insert(colors, "blue")
print(#colors, colors[1])
local prices: {[string]: number} = {tea = 4, coffee = 7}
prices.milk = 2

-- Loop over an array in order. A dictionary has no fixed order.
for index, color in colors do
    print(index, color)
end

local function double(n: number): number
    return n * 2
end

if count > 2 and label ~= "" then
    print(double(count), if prices.sugar == nil then "no sugar" else "sugar")
end

-- Strings: a method call uses a colon, and `..` joins.
print(("a,b"):split(",")[2], string.upper(label) .. "!", string.format("%.2f", 1.5))
```

<!-- sample: output -->

```text
3	red
1	red
2	green
3	blue
6	no sugar
b	TEA!	1.50
```
