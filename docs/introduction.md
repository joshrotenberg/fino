# Fino

Fino runs scripts written in [Luau](https://luau.org), a small typed language that grew out of Lua. One program, `fino`, holds the language, a type checker and a standard library. The library covers files, processes, HTTP, SQLite, JSON, CSV, TOML, YAML and more. There is no package to install next to it.

Use it for the jobs you would otherwise give to a shell script or a short Python program: rename files, reshape data, call an API, run commands and check their results.

This is a complete Fino script. It counts the words in each text file of a directory.

<!-- sample: file=count.luau -->

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local directory = argv[1] or "."
for _, path in fs.glob(ctx, directory, "*.txt") do
    local words = 0
    for _ in string.gmatch(fs.read(ctx, path), "%S+") do
        words += 1
    end
    print(words, path)
end
```

```sh
mkdir notes
echo "buy green tea" > notes/monday.txt
echo "write the report" > notes/tuesday.txt
fino count.luau notes
```

<!-- sample: output -->

```text
3	notes/monday.txt
3	notes/tuesday.txt
```

## Where to go next

- [Install Fino](guide/install.md), then write [your first script](guide/first-script.md).
- The everyday guides each solve one kind of task with complete scripts: [arguments](guide/arguments.md), [files](guide/files.md), [commands](guide/commands.md), [parallel work and time limits](guide/concurrency.md), [JSON](guide/json.md), [HTTP](guide/http.md), [SQLite](guide/sqlite.md) and [errors](guide/errors.md).
- The [cookbook](cookbook.md) lists small finished scripts to copy.
- The [module reference](reference/README.md) describes every function with its options, limits and errors. `fino doc fs` prints the page of a module in a terminal, and `fino doc fs.read` prints one entry.
- [Check scripts](guide/checking.md), [test them](guide/testing.md), group them into [project tasks](guide/tasks.md) and [build one executable](guide/build.md).

Fino's test suite runs or checks the examples in this book, except a few that need another program, an account, an optional feature or a long build. The installation commands are one of them. Fino is in development before its first release, so names can still change.
