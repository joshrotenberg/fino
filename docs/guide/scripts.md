# Scripts and modules

A Fino file is one of three things: a plain script, a script with the `-- fino: script` marker, or a module that other files load.

## Plain scripts

An unmarked `.luau` file that finishes with no return value or a single `nil` runs directly with `fino FILE`. It gets no context and no arguments, so it suits calculations and quick tests.

```luau
print(os.date("!%Y-%m-%d", 0))
```

<!-- sample: output -->

```text
1970-01-01
```

## Scripts with ctx and argv

Put `-- fino: script` at the top of a `.luau` file, after any leading Luau directives such as `--!strict` and `--!native`. The runner calls the file with the host context and a 1-based array of script arguments. Pass the `...` of the file to `host.arguments` from `@fino/host` to bind both values with their types. Use the marker when the script needs `ctx` and `argv`, returns a value for the [interactive workspace](repl.md), or runs as a [project task](tasks.md).

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

local message = if #argv == 0 then "hello, Luau" else table.concat(argv, "|")
io.write_line(ctx, message)
return {message = message}
```

This is the [example script](../../crates/fino/examples/script.luau) in the repository. From a checkout, run it, open it in the prompt and build it.

<!-- sample: checkout -->

```sh
script=crates/fino/examples/script.luau
fino check "$script"
fino "$script" --help --
fino build --bytecode "$script" -o hello-luau
./hello-luau hello
```

<!-- sample: output -->

```text
--help|--
hello
```

With `-i`, the first returned value becomes `workspace` in the [Fino prompt](repl.md). The prompt also has the same `ctx` and `argv` tables. A script can omit its return value.

<!-- sample: transcript checkout -->

```text
$ fino -i crates/fino/examples/script.luau hello
hello
fino=> workspace.message
"hello"
```

## Split a script into modules

Put reusable code in a module: a file that returns a value, usually a table of functions. Load it with a path that starts with `./` or `../`, without the `.luau` ending. The path starts at the file that contains the `require`.

<!-- sample: file=prices.luau -->

```luau
--!strict
export type Item = {name: string, cents: number}

local function format(cents: number): string
    return string.format("%d.%02d", cents // 100, cents % 100)
end

local function total(items: {Item}): number
    local sum = 0
    for _, item in items do
        sum += item.cents
    end
    return sum
end

return {format = format, total = total}
```

<!-- sample: file=receipt.luau -->

```luau
--!strict
local prices = require("./prices")

local items: {prices.Item} = {{name = "tea", cents = 450}, {name = "milk", cents = 125}}
print(prices.format(prices.total(items)))
```

```sh
fino receipt.luau
```

<!-- sample: output -->

```text
5.75
```

A module can also run on its own. A file that returns a table with a `main` function runs that function with `ctx` and `argv`. A `tasks` table holds [named entry points](tasks.md#compose-named-tasks) for `fino task FILE NAME`.

<!-- sample: file=double.luau -->

```luau
--!strict
local host = require("@fino/host")

local function double(n: number): number
    return n * 2
end

return {
    double = double,
    main = function(_ctx: host.Context, argv: {string})
        print(double(assert(tonumber(argv[1]), "give a number")))
    end,
}
```

```sh
fino double.luau 21
```

<!-- sample: output -->

```text
42
```

[Typed imports and runtime validation](../../crates/fino/examples/type-exports)

## Evaluate a line

`fino -e` runs Luau text and prints its first non-nil result. A script file whose first line is `#!/usr/bin/env fino` runs the same code, and it can return a value. You can make it executable on Unix.

```sh
fino -e 'return 2 * 21'
printf '#!/usr/bin/env fino\nreturn 2 * 21\n' > answer.luau
chmod +x answer.luau
./answer.luau
```

<!-- sample: output -->

```text
42
42
```

## Names that start with a dash

Use `fino ./-name.luau` to run a script whose name starts with a dash. On a direct run, Fino handles built-in options first. Another name that starts with a dash runs as a local file if there is one, and is an unknown option otherwise. Arguments after the script path or task name are passed through literally.

## Run a script from Rust

In Rust, `fino::load_entry(&lua, path)` returns an `Entry::Script(function)` for a top-level script. It compiles the script without running it. Call `function.call::<mlua::Value>((&ctx, &argv))` in the same VM to run it with your providers and get the first returned value. Provide the services the script uses. If you change a loaded module into a script on disk, use a fresh VM to pick up the change. [Rust and CLI tests](../../crates/fino/tests/script.rs) · [Embed Fino](embedding.md)
