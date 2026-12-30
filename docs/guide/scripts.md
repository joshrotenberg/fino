# Scripts and modules

A Fino file is one of three things: a plain script, a script that receives `ctx` and `argv`, or a module that other files load.

## Plain scripts

A `.luau` file with neither a `-- fino: script` marker nor a `#!` line runs directly with `fino FILE` when it returns nothing or a single `nil`. It gets no context and no arguments, so it suits calculations and quick tests.

```luau
print(os.date("!%Y-%m-%d", 0))
```

<!-- sample: output -->

```text
1970-01-01
```

## Scripts with ctx and argv

Put `-- fino: script` at the top of a `.luau` file. Only a `#!` line and Luau directives such as `--!strict` and `--!native` can come before it. After any other comment or code, the marker has no effect and `...` is empty. The runner calls the file with the host context and a 1-based array of script arguments. Pass the `...` of the file to `host.arguments` from `@fino/host` to bind both values with their types. Use the marker when the script needs `ctx` and `argv`, returns a value for the [interactive workspace](repl.md), or runs as a [project task](tasks.md).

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

## Find the directory of the script

A relative path starts at the directory where you run `fino`, not at the script. Fino has no function that returns the location of the script. On macOS and Linux, `debug.info(1, "s")` gives the absolute path of the file that calls it, and `path.dirname` takes the directory from it.

<!-- sample: file=tools/motto.luau files="tools/" -->

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local path = require("@fino/path")
local ctx = host.arguments(...)

local file = debug.info(1, "s")
if string.sub(file, 1, 1) ~= "/" then
    error(`cannot tell where this script is: {file}`, 0)
end
local directory = path.dirname(ctx, file)
print(fs.read(ctx, path.join(ctx, directory, "motto.txt")))
```

```sh
echo "measure twice" > tools/motto.txt
ln -s tools/motto.luau motto
mkdir elsewhere
cd elsewhere
fino ../tools/motto.luau
fino ../motto
```

<!-- sample: output -->

```text
measure twice

measure twice

```

Symbolic links are resolved, so the result is the directory of the real file. Keep the test for `/`. The text is not a full path in two cases:

- A path longer than 255 bytes loses its beginning and starts with `...`.
- In an [executable](build.md), the text is a relative name such as `motto.luau`.

A script that must work in these cases can take the directory as an argument. Fixed data can also go into a [module](#split-a-script-into-modules). `require` starts at the file that contains it, and `fino build` includes the module.

## Evaluate a line

`fino -e` runs Luau text and prints its first non-nil result. A script file whose first line is `#!/usr/bin/env fino` can run the same code and prints the result in the same way.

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

## Make a script a command

On Unix, a script can run by its own name. Put `#!/usr/bin/env fino` on the first line, before `--!strict` and the marker. Save this as `greet.luau`.

<!-- sample: file=greet.luau -->

```luau
#!/usr/bin/env fino
--!strict
-- fino: script
local host = require("@fino/host")
local _ctx, argv = host.arguments(...)

for _, name in argv do
    print("hello, " .. name)
end
```

```sh
chmod +x greet.luau
./greet.luau Ada --help
fino check greet.luau
```

<!-- sample: output -->

```text
hello, Ada
hello, --help
```

Every argument reaches the script, also `--help`. The file name must end in `.luau` or `.lua`. A file with a `#!` line gets `ctx` and `argv` even without the marker, also as a [project task](tasks.md).

A symbolic link gives the script a shorter name. Put the link in a directory on your `PATH` to call it from anywhere.

```sh
ln -s greet.luau greet
./greet Grace
```

<!-- sample: output -->

```text
hello, Grace
```

To give the script to someone who has no Fino, [build an executable](build.md).

## Names that start with a dash

Use `fino ./-name.luau` to run a script whose name starts with a dash. On a direct run, Fino handles built-in options first. Another name that starts with a dash runs as a local file if there is one, and is an unknown option otherwise. Arguments after the script path or task name are passed through literally.
