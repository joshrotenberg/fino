# Build an executable

`fino build` turns a script and its modules into one executable file. The person who receives it does not need Fino.

<!-- sample: file=greeting.luau -->

```luau
--!strict
return function(name: string): string
    return "hello, " .. name
end
```

<!-- sample: file=greet.luau -->

```luau
--!strict
-- fino: script
local greeting = require("./greeting")
local host = require("@fino/host")
local _ctx, argv = host.arguments(...)
print(greeting(argv[1] or "world"))
```

```sh
fino check greet.luau
fino build greet.luau -o greet
rm greet.luau greeting.luau
./greet Ada
```

<!-- sample: output -->

```text
hello, Ada
```

The file contains the whole runtime, so even a small script gives a file of many megabytes. It runs on the operating system and processor type of the `fino` that built it. On Linux it also needs the same [system libraries](install.md) as that `fino`, so an older distribution can refuse to start it. Check the script before you build, because `fino build` does not report type errors.

With `fino` on `PATH`, [build and relocate a two-file program](../standalone.md) shows the same steps with more detail on what to send.

The file also carries the Luau source, and anyone who has it can read that. A `--bytecode` build leaves the source out but keeps string constants and names. Do not put a password or token in a script. Read it with [`env.get`](arguments.md#read-environment-variables) when the program runs.

## Source and bytecode

A prebuilt Fino runner can package a script for its own platform. Give the builder the entry file and its local modules. It follows literal relative imports and stores the Luau and compatible Lua files in a copy of the runner. The optional `--bytecode` flag compiles those modules to Luau bytecode and leaves their source out. An error in either format names the file and line. At the [prompt](repl.md), `:source` cannot show the functions of a bytecode app. Both formats use the embedded VM.

The recipient still needs every external program that the script runs. The executable passes every argument to the script, `--help` and `-i` included. Set `FINO_REPL=1` in its environment to open the [prompt](repl.md) after the script runs. An empty value or `0` does not. The app removes the variable before the script starts, so an app that the script runs opens no prompt of its own. [Build and inspect a larger example](repository-examples.md#build-and-move-line-total)
