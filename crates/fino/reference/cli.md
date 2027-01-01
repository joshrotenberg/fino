Describe a command line in a table and read it into a typed table.

`cli.parse` reads the arguments of a script. It prints the help for `--help`, and it ends the script with status 2 and a message when the command line is wrong. `cli.try_parse` returns the same outcomes as data. The other functions describe the parts: `cli.flag`, `cli.string`, `cli.number`, `cli.integer`, `cli.choice` and `cli.custom` each describe one value, `cli.list` describes several, and `cli.command` describes a subcommand.

The table that describes a command line has these fields:

- `name`: The name that the help and the errors show. Required.
- `about`: What the script does. The help starts with it.
- `version`: Makes `--version` and `-V` print the name and this text.
- `arguments`: The values that are read by position, by name. They are read in the order in which the calls that describe them run, so write each call inside this table.
- `options`: The values that are given as `--name`, by name.
- `commands`: The subcommands by name, each made with `cli.command`.

A name has letters, digits and underscores. `ignore_case` is `--ignore-case` on the command line and `args.ignore_case` in the script. Arguments and options share one table of results, so each name is used once.

Every function that describes a value takes a table of settings, which can be empty:

- `help`: The text beside the value in the help.
- `short`: One letter. `short = "n"` also accepts `-n`.
- `default`: The value when none is given.
- `env`: An environment variable to read when the command line does not give the value.
- `placeholder`: The word that stands for the value in the help. The name in capitals otherwise.
- `required`: `required = true` makes an option necessary, or a list that needs one value or more.
- `optional`: `optional = true` allows an argument to be left out.

An argument is required unless it has `default` or `optional`. An option can be left out unless it has `required`. A value that can be missing has a type such as `string?`. The command line comes before the environment variable, and that comes before the default.

These forms are accepted:

- `--limit 3`, `--limit=3`, `-n 3` and `-n3`.
- `-cn3` for the flag `-c` and `-n 3`.
- Options before, between and after the arguments. The options of the script itself come before the name of a subcommand.
- `--`, after which every word is an argument, the name of a subcommand or an argument of it.
- A negative number as a value or an argument. Another value that starts with `-` needs the form `--since=-3d`.

A mistake in the description raises an error when the script starts. `fino check` finds most of them before that, such as a misspelled setting.

## parse

Reads `argv` and returns the values by name, with one field for each argument and option in `spec`. `args.command` holds the subcommand when `spec` has `commands`.

For `--help` or `-h` it prints the help to standard output and ends the script with status 0. `--version` works the same way when `spec` has a `version`. A wrong command line ends the script with status 2. The message goes to standard error, with a usage line and the way to get help.

Raises an error for a mistake in `spec` and when `ctx` is not the script context.

```luau args="--shout Ada Grace"
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "greet",
    about = "Greet some people.",
    arguments = {names = cli.list(cli.string({help = "Who to greet"}))},
    options = {
        shout = cli.flag({help = "Use capitals"}),
        greeting = cli.string({default = "hello", help = "What to say"}),
    },
})
for _, name in args.names do
    local text = `{args.greeting}, {name}`
    print(if args.shout then string.upper(text) else text)
end
```

```text
HELLO, ADA
HELLO, GRACE
```

A wrong command line:

```luau args="--limit ten" status=2
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {name = "top", options = {limit = cli.integer({default = 10})}})
print(args.limit)
```

```text
```

```text stderr
top: --limit: expected a whole number, got 'ten'
usage: top [OPTIONS]
try 'top --help'
```

## try_parse

Reads `argv` without printing, ending the script or using the context. The result has a `kind`: `"args"` with the values in `args`, `"help"` with the text of the help or the version in `text`, or `"error"` with the reason in `message`. Use it in tests, and in a host that decides itself what to print.

`environment` holds the variables that `env` settings read. Without it they are not read.

Raises an error for a mistake in `spec`.

```luau
--!strict
local cli = require("@fino/cli")

local spec = {
    name = "serve",
    options = {port = cli.integer({env = "PORT", default = 8080})},
}
for _, argv in {{}, {"--port", "http"}, {"--port", "80"}} :: {{string}} do
    local result = cli.try_parse(argv, spec, {PORT = "9000"})
    if result.kind == "args" then
        print(result.args.port)
    elseif result.kind == "error" then
        print(result.message)
    end
end
```

```text
9000
--port: expected a whole number, got 'http'
usage: serve [OPTIONS]
try 'serve --help'
80
```

## command

Describes one subcommand, with the fields `about`, `arguments`, `options` and `commands`. It returns `spec` itself, and remembers when it was made: the help lists the commands in that order.

After `cli.parse`, `args.command.name` is the name of the chosen command and `args.command.args` holds its values. Test the name first, so that the type checker knows which values there are. A command line without a command is an error. `cli.Args<typeof(add)>` names the type of the values, for a function that takes them.

```luau args="add tea --count 2"
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local add = cli.command({
    about = "Put an item on the list",
    arguments = {item = cli.string({})},
    options = {count = cli.integer({default = 1})},
})
local clear = cli.command({about = "Empty the list"})

local function run_add(args: cli.Args<typeof(add)>)
    print("add", args.count, args.item)
end

local command = cli.parse(ctx, argv, {name = "shop", commands = {add = add, clear = clear}}).command
if command.name == "add" then
    run_add(command.args)
elseif command.name == "clear" then
    print("clear")
end
```

```text
add	2	tea
```

## flag

Describes an option without a value. It is `true` when given and `false` otherwise. A flag accepts the settings `help` and `short`.

```luau args="-v"
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "sync",
    options = {verbose = cli.flag({short = "v"}), dry_run = cli.flag({})},
})
print(args.verbose, args.dry_run)
```

```text
true	false
```

## string

Describes a value that is used as it is written.

```luau args="notes.txt"
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "show",
    arguments = {file = cli.string({}), to = cli.string({optional = true})},
    options = {title = cli.string({default = "untitled"})},
})
print(args.file, args.to, args.title)
```

```text
notes.txt	nil	untitled
```

## number

Describes a decimal number, such as `3`, `-0.5` or `1e3`. Hexadecimal numbers, `inf` and `nan` are errors.

```luau args="--scale 1.5"
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {name = "resize", options = {scale = cli.number({default = 1})}})
print(args.scale * 2)
```

```text
3
```

## integer

Describes a whole number between -9007199254740991 and 9007199254740991, written in digits. `3.0` and `1e3` are errors.

```luau args="--offset -2"
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {name = "shift", options = {offset = cli.integer({required = true})}})
print(args.offset + 1)
```

```text
-1
```

## choice

Describes a value that is one of the names in `choices`. Each name has a help text, which the help lists in alphabetical order. When all the texts are empty, the help shows only the names. The type of the value is a union such as `"json" | "text"`.

```luau args="--help"
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "export",
    options = {
        format = cli.choice({json = "One object per line", csv = "With a header"}, {default = "csv", help = "Output"}),
        level = cli.choice({low = "", high = ""}, {help = "Detail"}),
    },
})
print(args.format, args.level)
```

```text
usage: export [OPTIONS]

Options:
      --format FORMAT  Output [default: csv]
                         csv   With a header
                         json  One object per line
      --level LEVEL    Detail [high, low]
  -h, --help           Print this help
```

## custom

Describes a value that the function `read` makes from the text. The type of the value is the type that `read` returns. To refuse a text, `read` raises an error with the reason. Pass `0` as the second argument of `error`, which leaves the position in the script out of the message. `read` must not return `nil`.

`default` is a value of the type that `read` returns, not a text for `read`. `fino check` compares only whether it is a string, a number, a table and so on.

```luau args="2x3"
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local function size(text: string): {width: number, height: number}
    local width, height = string.match(text, "^(%d+)x(%d+)$")
    if width == nil or height == nil then
        error(`expected WIDTHxHEIGHT, got '{text}'`, 0)
    end
    return {width = tonumber(width) or 0, height = tonumber(height) or 0}
end

local args = cli.parse(ctx, argv, {name = "area", arguments = {size = cli.custom(size, {})}})
print(args.size.width * args.size.height)

local bad = cli.try_parse({"big"}, {name = "area", arguments = {size = cli.custom(size, {})}})
print(if bad.kind == "error" then bad.message else "")
```

```text
6
SIZE: expected WIDTHxHEIGHT, got 'big'
usage: area SIZE
try 'area --help'
```

## list

Describes several values of one kind, as an array. An option in a list can be given more than once. An argument in a list takes all the arguments that are left, so it comes last, and it cannot be used together with `commands`.

`item` is one value, such as `cli.string({})`. Its settings apply to the list. Without a value the list is empty, unless `item` has `required`. A list takes no `default`, `optional` or `env`.

```luau args="a.txt b.txt --tag red --tag=blue"
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "tag",
    arguments = {files = cli.list(cli.string({required = true}))},
    options = {tag = cli.list(cli.string({}))},
})
print(#args.files, table.concat(args.tag, "+"))
```

```text
2	red+blue
```

## type Param

A described value, which `cli.string` and the other functions return. Its fields are for the type checker: a script never reads them.

- `value`: The type of the value that `cli.parse` returns.
- `presence`: What happens when the value is not given.

## type Parsed

The result of `cli.try_parse`. `A` is the type of the values.
