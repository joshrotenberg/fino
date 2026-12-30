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

The file contains the whole runtime, so even a small script gives a file of many megabytes. It runs on the operating system and processor type of the `fino` that built it. Check the script before you build, because `fino build` does not report type errors.

With `fino` on `PATH`, [build and relocate a two-file program](../standalone.md) shows the same steps with more detail on what to send.

## Source and bytecode

A prebuilt Fino runner can package a script for its own platform. Give the builder the entry file and its local modules. It follows literal relative imports and stores the Luau and compatible Lua files in a copy of the runner. The optional `--bytecode` flag compiles those modules to Luau bytecode before packaging. Both formats use the embedded VM.

With `fino` on `PATH`, [build and relocate a two-file Luau program](../standalone.md) without a checkout.

From a release build, try line-total with the runner and inputs copied outside the checkout.

<!-- sample: checkout -->

```sh
cargo build --release --locked --features mcp,sqlite
demo=$(mktemp -d)
cp target/release/fino "$demo/fino"
cp -R crates/fino/examples/line-total "$demo/source"
cd "$demo"
./fino build source/main.luau -o line-total
./fino build --bytecode source/main.luau -o line-total-bytecode
mkdir apps
mv line-total line-total-bytecode apps/
mv source source.saved
cd apps
./line-total coffee
./line-total-bytecode coffee
```

<!-- sample: output -->

```text
coffee 18.00
coffee 18.00
```

The recipient needs only the executable for line-total. Scripts that invoke external programs still need those programs at runtime. The standalone app passes arguments such as `--help` and `task` to the script. A leading `-i` enters the live REPL after the script runs. Rebuild after saving changes to the source files.

## Look inside an executable

Start either executable with `-i` in the same directory. Both formats carry the original Luau source even after the build directory is removed.

<!-- sample: transcript same-directory -->

```text
$ ./line-total-bytecode -i coffee
coffee 18.00
fino=> :help refresh
refresh (1 parameter)
main.luau:5
fino=> :source refresh
main.luau:5
local function refresh(row: rows.Row): rows.Row
    return rows.discount(10, row)
end
```

Use `fino check FILE` for static type diagnostics before building. Packaging runs in the installed Fino runner. [Local install and relocation rehearsal](../runtime-qualification.md#installed-runner-and-relocated-apps)
