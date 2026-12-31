# Arguments, environment, input and output

A script gets its arguments, environment variables and input through `ctx` and `argv`. [Your first script](first-script.md) explains the lines at the top of each example.

Every function, option and limit: [`cli`](../reference/cli.md), [`host`](../reference/host.md), [`env`](../reference/env.md) and [`io`](../reference/io.md) in the module reference.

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

## Parse options

`cli.parse` takes a table that describes the command line and returns a typed table. It prints help and errors, so the rest of the script only sees good values.

<!-- sample: file=search.luau -->

```luau
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "search",
    about = "Print the lines that contain TEXT.",
    arguments = {
        text = cli.string({help = "Text to find"}),
        files = cli.list(cli.string({required = true, help = "Files to read"})),
    },
    options = {
        ignore_case = cli.flag({short = "c", help = "Match upper and lower case"}),
        limit = cli.integer({short = "n", default = 10, help = "Stop after this many lines"}),
        format = cli.choice({text = "FILE:LINE", json = "One object per line"}, {default = "text", help = "Output"}),
        since = cli.string({env = "SEARCH_SINCE", help = "Skip older files"}),
    },
})
print(args.text, #args.files, args.ignore_case, args.limit, args.format, args.since)
```

```sh
fino search.luau -cn3 --format=json tea a.txt b.txt
fino search.luau tea a.txt --ignore-case
fino search.luau --help
```

<!-- sample: output -->

```text
tea	2	true	3	json	nil
tea	1	true	10	text	nil
Print the lines that contain TEXT.

usage: search [OPTIONS] TEXT FILES...

Arguments:
  TEXT   Text to find
  FILES  Files to read

Options:
  -c, --ignore-case    Match upper and lower case
  -n, --limit LIMIT    Stop after this many lines [default: 10]
      --format FORMAT  Output [default: text]
                         json  One object per line
                         text  FILE:LINE
      --since SINCE    Skip older files [env: SEARCH_SINCE]
  -h, --help           Print this help
```

A wrong command line ends the script with status 2.

<!-- sample: fails=2 -->

```sh
fino search.luau tea a.txt --limit many
```

<!-- sample: stderr -->

```text
search: --limit: expected a whole number, got 'many'
usage: search [OPTIONS] TEXT FILES...
try 'search --help'
```

`fino check` knows the type of each value. `args.limit` is a `number`, `args.format` is `"json" | "text"`, and `args.since` is `string?`, because it has no default. A misspelled `args.limt` is an error.

- An argument is required unless it has `default` or `optional = true`. An option can be left out unless it has `required = true`.
- Arguments are read in the order in which their `cli` calls run. Write each call inside `arguments`, as here, and the order is the one you see.
- Options can stand before, between and after arguments. `--` ends them, so `fino search.luau -- --help notes.txt` searches for `--help`.
- A value that starts with `-` needs `=`, as in `--since=-3d`. A negative number does not.

An app from `fino build` takes a leading `-i` for itself and [opens the prompt](build.md#source-and-bytecode). Give an option another short name if the script is to be built.

Every function and setting: [`cli`](../reference/cli.md). [Larger example](../../crates/fino/examples/cookbook/flags.luau)

## Add subcommands

`commands` gives a script several commands, each with its own arguments and options. `args.command` holds the name of the chosen one and its values. Test the name to reach them.

<!-- sample: file=journal.luau -->

```luau
--!strict
local cli = require("@fino/cli")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local replay = cli.command({
    about = "Print the last events",
    arguments = {database = cli.string({help = "Journal file"})},
    options = {limit = cli.integer({short = "n", default = 10, help = "How many events"})},
})
local import = cli.command({
    about = "Add events from a JSON Lines file",
    arguments = {
        database = cli.string({help = "Journal file"}),
        file = cli.string({help = "Events"}),
    },
})

local function run_replay(args: cli.Args<typeof(replay)>)
    print("replay", args.database, args.limit)
end

local args = cli.parse(ctx, argv, {
    name = "journal",
    about = "Read an agent journal.",
    options = {verbose = cli.flag({short = "v", help = "Say what is happening"})},
    commands = {replay = replay, import = import},
})
local command = args.command
if command.name == "replay" then
    run_replay(command.args)
elseif command.name == "import" then
    print("import", command.args.file, args.verbose)
end
```

```sh
fino journal.luau replay events.db -n 5
fino journal.luau -v import events.db new.jsonl
fino journal.luau --help
```

<!-- sample: output -->

```text
replay	events.db	5
import	new.jsonl	true
Read an agent journal.

usage: journal [OPTIONS] COMMAND

Commands:
  replay  Print the last events
  import  Add events from a JSON Lines file

Options:
  -v, --verbose  Say what is happening
  -h, --help     Print this help
```

The options of the script itself come before the command. `fino journal.luau replay --help` prints the help of one command. Commands can have commands of their own.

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

`io.read_all` returns all input at once, for example for a JSON document. It accepts up to 16 MiB, and more raises an error. A second argument sets another limit in bytes.

<!-- sample: file=stdin-size.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

print(#io.read_all(ctx))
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
