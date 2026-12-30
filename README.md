<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/fino-dark.svg">
    <img src="assets/logo/fino.svg" alt="Fino" width="320">
  </picture>
</p>

# Fino

Fino is a standalone Luau runtime for scripting, project automation, and agent tools. It includes a CLI and REPL, typed standard libraries, Rust embedding, project tasks, standalone builds, and opt-in MCP over stdio and Streamable HTTP. The [runtime roadmap](docs/runtime-plan.md) tracks Lune and Lute compatibility, Bun-style workflows, and agent namespaces.

## Quickstart

Build from the checkout root with the Rust 1.100.1 toolchain installed through rustup and a native C/C++ toolchain with C++17 support. A build for another target needs that toolchain for the host as well, because the build compiles the standard modules with a host copy of Luau.

```sh
cargo +1.100.1 build --locked -p fino --bin fino --features mcp,sqlite
target/debug/fino check crates/fino/examples/script.luau
target/debug/fino crates/fino/examples/script.luau
```

The check succeeds silently and the script prints `hello, Luau`. From the same checkout root, run the example project's report task with literal arguments.

```sh
(
  runner="$PWD/target/debug/fino"
  cd crates/fino/examples/project-tasks &&
    "$runner" tasks run report --help -- "two words"
)
```

The final line is `--help|--|two words`. [Project tasks](#run-project-tasks) · [Luau runtime contracts](docs/runtime-plan.md#runtime-contracts) · [Contributor guide](CONTRIBUTING.md)

The planned 0.1.0 archives target macOS 15 arm64 and Ubuntu 24.04 Linux x86-64 with the `mcp,sqlite` features. Pass `--mcp` to opt in at runtime. Public hosted qualification and reviewed archives are pending. [Archive install instructions](release/QUICKSTART.md) · [Local release rehearsal](release/README.md#local-rehearsal)

## Preview limitations

- `fino check` reports an unknown key only in an option table written where the checker knows its type, such as the call itself. Most providers reject an unknown key when the script runs, but `tcp.connect` and the `mcp` functions ignore it. [Checked options](docs/check-diagnostics.md#option-keys-and-module-functions)
- The CSV decoder accepts unterminated quoted fields and can treat later records as part of the same field. Validate input separately when your workflow must reject malformed CSV. [CSV codec](#encode-and-decode-csv)

## Run a script

The runner embeds Luau 0.748 and its analyzer, so `fino check` works with the installed Fino binary. [Analyzer contract](docs/runtime-plan.md#runtime-contracts)

### Run top-level Luau

An unmarked `.luau` file that finishes with no return value or a single `nil` runs directly with `fino FILE`. For example, save `print("hello")` as `hello.luau` and run `fino hello.luau`. Use the script marker when the chunk needs `ctx` and `argv` or returns a value for the interactive workspace.

Put `-- fino: script` at the top of a `.luau` file, after any leading Luau directives such as `--!strict` and `--!native`. The runner calls the chunk with the host context and a 1-based array of script arguments. Pass the chunk's `...` to `host.arguments` from `@fino/host` to bind both values with their CLI types.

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

```sh
script=crates/fino/examples/script.luau
target/debug/fino check "$script"
target/debug/fino "$script" --help --
target/debug/fino -i "$script" hello
target/debug/fino build --bytecode "$script" -o hello-luau
./hello-luau hello
```

The second command prints `--help|--`. With `-i`, the first returned value becomes `workspace` in the Fino prompt. Try `workspace.message`. The prompt also has the same `ctx` and `argv` tables. A script can omit its return value. Use a module with `main` and `tasks` exports for named task dispatch, and put reusable code in modules that a script can import. [Runnable script](crates/fino/examples/script.luau)

Use `fino ./-name.luau` to run a dash-named script explicitly. On a direct run, Fino handles built-in options first. A remaining dash-prefixed name runs as a local source entry if it resolves to one, or produces an unknown-option error. Arguments after the script path or task name are passed through literally.

In Rust, `fino::load_entry(&lua, path)` returns an `Entry::Script(function)` for a top-level script. It compiles the chunk without running it. Call `function.call::<mlua::Value>((&ctx, &argv))` in the same VM to run it with your providers and get the first returned value. Provide the services the script uses. If you change a loaded module into a script on disk, use a fresh VM to pick up the change. [Rust and CLI tests](crates/fino/tests/script.rs)

### Exit with a status

A script that finishes exits with status 0. A script that raises an uncaught error exits with status 1 and prints the error with a stack traceback. Ctrl-C exits with 130. To choose another status, or to report an expected failure without a traceback, call `process.exit(ctx, status, message?)` from `@fino/process`.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local function count(text: string?): number
    return tonumber(text) or process.exit(ctx, 2, "usage: repeat.luau COUNT")
end
print(string.rep("fino ", count(argv[1])))
```

With no argument, the script prints `usage: repeat.luau COUNT` on stderr and exits with status 2.

- `status` is an integer from 0 to 255. `message` is a string, written to stderr as given, with a newline added unless it ends in one. Any other argument raises an ordinary error.
- Enclosing task scopes close first, so their children, connections and temporary files are released. Open SQLite transactions roll back. Buffered output is flushed before the message. A clean-up that fails during an exit is not reported.
- `pcall`, `xpcall` and coroutines do not stop an exit. The function that caught it ends at its next call, loop step or return, so clean-up code after a `pcall` does not run. Put resources in a [task scope](docs/task-scheduler.md) to release them on every path.
- The function has the return type `never`. The checker does not treat a bare call as the end of a branch. Write `return process.exit(...)` or `value or process.exit(...)` when the code after it depends on that.
- Under `fino test`, an exit with any status fails the test that called it, and the next test runs. To test code that exits, pass it a context with your own `process.exit` function that raises an error.
- In `fino tasks run`, status 0 completes that task and the run continues. Another status ends the run with that status. `fino tasks watch` prints the message and waits for the next edit.
- In the `-i` prompt, an exit ends Fino with that status. `fino repl --stdio` reports it as an evaluation error and keeps the session. An MCP tool run by `fino mcp serve` has no process capability, so the call fails and the server continues.
- A Rust host gets a `fino::ScriptExit` error value with the status and message. Its process never ends. Call the script inside `InterruptHandle::run`, which returns the exit even when the script caught it. To stop the script at its next call after it catches one, install the handle's VM hook.

[CLI and embedding tests](crates/fino/tests/script_exit.rs)

### Catch an error

The text of an error that `pcall` catches is its message. It has no `runtime error:` prefix and no traceback.

```luau
--!strict
-- fino: script
local json = require("@fino/json")

local ok, result = pcall(json.decode, "{")
if not ok then
    print(`settings.json: {result}`)
end
```

```text
settings.json: json.decode: EOF while parsing an object at line 1 column 1
```

- `error("text")` raises a string and `error(value)` raises that value, as in any Luau. An error from a function that Fino implements in Rust is a value whose `typeof` is `error`. Call `tostring(err)` before you pass one to a string function.
- The message of a native error keeps all its lines. Only lines at its end that have the form of a stack traceback are removed, even when they come from the output of another program.
- An uncaught error still prints the prefix and the traceback. So does a caught one that you raise again with `error(err, 0)`.
- To get the traceback of an error you handle, use `xpcall(f, function(err) return tostring(err) .. "\n" .. debug.traceback() end)`. For an error inside `task.scope` or `task.with_timeout`, put the `xpcall` inside the body, because the frames of the body are gone when the call returns.
- A Rust host keeps mlua's full text in its own VMs. Call `fino::shorten_caught_errors(&lua)` to get the text described here. The error value is the same either way, so `downcast_ref` finds the same types.

[CLI and embedding tests](crates/fino/tests/caught_errors.rs)

### Builtins are read-only

`fino` freezes Luau's builtin libraries before it loads a script, and each module binds the builtins' names when it loads. Luau can then call a builtin such as `math.floor` directly, keep its imports as constants and run top-level loops as native code. A script that tries to change a library gets an error at the assignment.

| Statement | Result |
| --- | --- |
| `math.floor = f`, `function string.trim() end`, `rawset(string, "trim", f)` or `getmetatable("").__index = t` | `attempt to modify a readonly table`. When the error ends a `fino` command, a hint that names the libraries follows |
| `local text = setmetatable({}, {__index = string})` then `function text.trim() end` | Extends the module's own table, which falls back to the library |
| `x = 5`, `math = t` or `print = f` in a module | Sets that module's own global |
| `_G.x = 5`, `rawset(_G, "x", 5)` or `_G.print = f` | Sets a global that every module reads |
| `rawget(_G, "bit32")`, `pairs(_G)` or `setmetatable(_G, mt)` | Work as in any Luau. `_G` is an ordinary table that holds the builtins, and Fino gives it no metatable |
| `_G.math = t`, `_G.type = f` or `rawset(_G, "math", t)` | Sets the name in `_G`. Modules that are already loaded keep the builtin |

Each library is a plain frozen table with no metatable, so `table.isfrozen(string)` is true and `table.clone(string)` returns an ordinary writable copy. The metatable that strings share is frozen as well, so a method call such as `("x"):upper()` always reaches the builtin. `fino check` in strict mode gives that copy the library's type and rejects a new member on it, so extend a table that falls back to the library, as in the second row.

A module binds the libraries `bit32`, `buffer`, `coroutine`, `debug`, `math`, `os`, `string`, `table`, `utf8` and `vector`, and the functions `assert`, `error`, `gcinfo`, `getfenv`, `getmetatable`, `ipairs`, `newproxy`, `next`, `pairs`, `pcall`, `rawequal`, `rawget`, `rawlen`, `rawset`, `select`, `setfenv`, `setmetatable`, `tonumber`, `tostring`, `type`, `typeof`, `unpack` and `xpcall` to the builtins when it loads. Its `math` and `type` then always mean the functions its direct calls run. Assigning one of these names in `_G` does not reach a module that is already loaded, including the module that makes the assignment: after `_G.math = t`, a `math.floor(1.5)` in the same file still calls the builtin. The new value is what `_G.math`, `rawget(_G, "math")` and `loadstring` chunks find. A loaded module finds it once the module calls `getfenv` or `setfenv`, or one of its functions is passed to them. A module that loads while any of these names is replaced or removed finds builtins by name as it runs, as every module did before builtins were frozen. It sees the new value, and it keeps running at that slower speed after the name is put back. Luau still evaluates a builtin call with constant arguments, such as `math.floor(1.5)`, when it compiles a module marked `--!optimize 2` or `--!native`, as it always has. To change what a builtin does, wrap it in a module and import the wrapper.

A module loads when it is first required. That holds for `fino FILE`, `fino -e`, `fino test`, an app from `fino build` with or without `--bytecode`, and a published MCP tool, so a replacement made before the first `require` of a module reaches it in each of them. A tool served by `fino mcp serve` keeps one VM for all its calls. No call can change a library or the metatable of strings, and the server puts the builtins back under their names in `_G` after each call, so one call cannot replace a builtin for the next. Other globals and module state last from call to call. [CLI and embedding tests](crates/fino/tests/builtins.rs)

### Evaluate inline and save a script

`fino -e` runs a Luau chunk and prints its first non-nil result. Use a first line of `#!/usr/bin/env fino` to run the same code as a script file.

```sh
fino -e 'return 2 * 21'
printf '#!/usr/bin/env fino\nreturn 2 * 21\n' > answer.luau
fino answer.luau
```

A shebang script can also be made executable on Unix. `fino check FILE` checks types with source locations and follows literal imports without running the entry or its providers. It preserves directives such as `--!strict` and `--!nocheck`. [Typed imports and runtime validation](crates/fino/examples/type-exports)

### Convert Lua modules experimentally

Lua conversion is experimental. Build it from source with `cargo build --locked -p fino --features lua-conversion`.

```sh
fino convert --from lua54 legacy.lua > legacy.luau
fino convert --json --from lua54 legacy.lua
```

The explicit command converts one file without executing it. The JSON response includes the Luau source and a 1-based line map. The standalone `fino-convert` Rust crate exposes the same VM-free `convert_module` function. A Fino build with the feature also re-exports it as `fino::lua_conversion`. Emitted modules can run in a build without conversion support.

For conversion on load, put `-- fino: lua51` or `-- fino: lua54` on the first nonblank line of a `.lua` file after any shebang and import it with a relative path, such as `require("./legacy.lua")`. Fino applies this opt-in when running, checking, or bundling the importing script. Marked source emits a `-- fino: aot` header that gives the resulting module an untyped boundary in `fino check`. Type annotations in a strict Luau caller still check its uses of the module. Unmarked compatible Lua files can use Fino's ordinary Luau loader.

The experimental converter accepts a subset of Lua 5.1 and 5.4 and emits code with Luau runtime semantics. It preserves Lua 5.1's literal interpretation of legacy escape spellings such as `\x` and `\z`, supports single initialized Lua 5.4 `<const>` locals, and reports some incompatible constructs at their original locations. Source must use LF or CRLF line endings. Lua 5.4 integer arithmetic, proper tail calls, automatic LuaRocks package resolution, and native Lua extension modules are outside this preview's compatibility contract. [Stock Lua and LuaRocks qualification](crates/fino/examples/lua-conversion-rocks)

A Lua module cannot add to `string`, `table` or another builtin library, because [Fino's builtins are read-only](#builtins-are-read-only). Conversion checks the statements that run when the module loads.

| Lua statement | Conversion |
| --- | --- |
| A recognised fill-in on one line, such as `table.unpack = table.unpack or unpack` | Wrapped as `if not table.unpack then … end` on the same line, wherever the statement is. Luau has the member, so nothing is assigned. If another module has put its own table under the library's name, the statement fills in what that table lacks |
| A fill-in in any other form, such as `table.unpack = table.unpack or compat["unpack"]` | Converted unchanged and not reported, unless it is a statement that adds to or replaces a library member at the module's top level, such as `table.unpack = (table).unpack or x`. It runs as plain Luau does |
| `function string.starts(s, p) … end` or `string.trim2 = f` | `legacy.lua:3:10: adding string.starts to a builtin library is unsupported` |
| `table.insert = f` or `table.unpack = unpack or table.unpack` | `legacy.lua:3:1: assigning to the builtin table.insert is unsupported` |
| An addition or a replacement inside a function or branch | Converted unchanged, because it may never run |
| An addition or a replacement after the module assigns the library's name, as in `local string = {}` or `table = {}` | Converted unchanged, because it writes to the module's own table. Assigning a parameter or nested local of that name, or `utf8 = utf8 or fallback`, does not count |

A fill-in is recognised when all of this holds. It is one assignment on one line. Its target is `library.member` in dot form, for a member Luau has. The library's name is not a local, a parameter or a loop variable there, and the module has not assigned it earlier in the file or used `getfenv`, `setfenv` or `_G` in a way that could rebind it. Its value is the same `library.member`, alone or followed by `or` and one plain expression, and that much may be in parentheses. A plain expression is a name, a dotted name, a number, a string, `true`, `false`, `nil`, or a call of a name or dotted name with plain arguments.

Recognised fill-ins are guarded. Any other write to a library that conversion leaves unchanged fails when it runs against Luau's own library, with `attempt to modify a readonly table` at its line. It works if the name refers to another table by then. Keep such helpers in a local or module table, such as `local text = setmetatable({}, {__index = string})`. Conversion also leaves additions and replacements alone once the module has used `getfenv`, `setfenv` or `_G` in a way that could rebind a library's name. `_G.table = {}` does not rebind `table` for the module that runs it, so a later `table.x = 1` there raises the same error.

Conversion reads one module at a time. It cannot see that another module has replaced a library for the whole program, as in `_G.string = setmetatable({}, {__index = string})`, and it still reports `function string.trim() end` in a converted module. Make the replacement in the module that extends the library, with `string = setmetatable({}, {__index = string})` before the first addition, or keep the additions in a local table.

### Convert an in-memory Lua graph from Rust

`fino::lua_conversion::convert_graph` takes a logical entry path and a caller-owned resolver. Supply each module's source, Lua dialect, and resolved import map, including imports deferred inside functions. It returns converted modules and per-module source maps without opening files or starting a VM. Use `fino::bundle::pack_lua_graph` to serialize that graph as a source bundle. [Two-module Rust example](crates/fino/examples/lua_graph_bundle.rs)

```sh
cargo run --locked -p fino --features lua-conversion --example lua_graph_bundle -- emit graph.fino
cargo run --locked -p fino --example lua_graph_bundle -- run graph.fino
```

The first command writes the bundle and prints its source maps as JSON. The second loads it in a fresh VM with conversion disabled and prints `42`. The bundle can also be loaded by calling `fino::bundle::SourceBundle::parse` and `load_module` in a Rust application.

## Edit a live row

```text
$ fino -i crates/fino/examples/line-total/main.luau coffee
coffee 18.00
fino=> workspace.quantity = 6
fino=> rawequal(workspace, refresh(workspace))
true
fino=> workspace.total
27
```

The Luau prompt sees `workspace` from the entry, exported names such as `refresh`, the full `module` export table, and the entry's `ctx` and `argv`. Assign a global in the prompt to reuse it on later inputs. Tab completes live names, including exports and builtins, and directly stored table members after a dot. The prompt supports expressions, statements, multiline blocks, and inspection. Type `:help` to list the commands. Press Ctrl-D at an empty prompt to exit.

The prompt displays tables on one line using Luau notation. For example, `{"tea", price = 5}` keeps its positional value and named field. Sparse indices are explicit, as in `{1, [3] = 7}`. Nested tables and tables with more than 16 entries display as `{…}`.

A vector field displays as `_G.vector.create(x, y, z)`. The qualified name still works when a prompt variable or module export is named `vector`. Re-evaluating it assumes `_G` refers to the standard global table.

## Build a standalone executable

A prebuilt Fino runner can package a script for its own platform. Give the builder the entry file and its local modules. It follows literal relative imports and stores the Luau and compatible Lua files in a copy of the runner. The optional `--bytecode` flag compiles those modules to Luau bytecode before packaging. Both formats use the embedded VM.

With `fino` on `PATH`, [build and relocate a two-file Luau program](docs/standalone.md) without a checkout.

From a release build, try line-total with the runner and inputs copied outside the checkout. A runner built with `--profile dist` (in `target/dist`) is a third smaller, and so is each executable it builds.

```sh
cargo build --release --locked
demo=$(mktemp -d)
cp target/release/fino "$demo/fino"
cp -R crates/fino/examples/line-total "$demo/source"
(
  cd "$demo"
  ./fino build source/main.luau -o line-total
  ./fino build --bytecode source/main.luau -o line-total-bytecode
  mkdir apps
  mv line-total line-total-bytecode apps/
  mv source source.saved
  cd apps
  ./line-total coffee
  ./line-total-bytecode coffee
)
```

Each executable prints `coffee 18.00`. The recipient needs only the executable for line-total. Scripts that invoke external programs still need those programs at runtime. The standalone app passes arguments such as `--help` and `task` to the script. A leading `-i` enters the live REPL after the script runs. Rebuild after saving changes to the source files.

### Look up a bundled function

Start either executable with `-i`. Both formats carry the original Luau source even after the build directory is removed.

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

Use `fino check FILE` for static type diagnostics before building. Packaging runs in the installed Fino runner. [Local install and relocation rehearsal](docs/runtime-qualification.md#installed-runner-and-relocated-apps)

### Inspect and complete a live row

Start either relocated executable with `-i coffee`. Inspection reads the fields on the row returned by `main`.

```text
fino=> :inspect workspace
table
  label = "coffee"
  price = 5
  quantity = 4
  total = 18
fino=> workspace.note = "fresh"
```

In the same terminal, type `workspace.` and press **Tab** once. The choices include `workspace.label`, `workspace.note`, `workspace.price`, `workspace.quantity` and `workspace.total`. Now type `no` and press **Tab** to complete `workspace.note`. Press **Enter** to read `"fresh"`. Assigning `nil` to the field removes it from the next completion. For a large table, type the first letters of the field name to narrow the choices. Inspection shows the stored fields, including nested tables and functions as type markers. Tab suggests string keys you can write as Luau field expressions.

## Embed in Rust

If your Rust project and the `fino` checkout share a parent directory, add this to your project’s `Cargo.toml`.

```toml
[dependencies]
fino = { path = "../fino/crates/fino" }
```

Keep the checkout intact. Fino’s build script reads `Cargo.lock` and compiles sources from `vendor/luau-analysis/` at the checkout root. Import VM types such as `Lua`, `Function` and `Table` from `fino::mlua`.

Run the embedding example from the Fino checkout root.

```sh
cargo run --locked --example embed
```

The example creates a table in its own Luau VM, loads the Fino module once with `fino::load_module(&lua, path)`, and saves its exported `refresh` function. The host changes the row quantity from 4 to 6 between calls. It prints `tea 18.00` and `tea 27.00`. Both calls return the original table. The host controls its VM’s native codegen and can opt into the same process provider as the CLI through `fino::standard_context`. [Rust example](crates/fino/examples/embed.rs)

A host VM keeps Luau's writable builtins, and modules in it look every builtin up at run time. Call `fino::freeze_builtins(&lua)` to run modules at the speed of the `fino` command under [the same rules](#builtins-are-read-only). Add your own members to a builtin library before the call. Do not replace an existing builtin before it, because Luau's direct calls would still run the original. The global table keeps its contents and any metatable you gave it, and your later changes to it still reach loaded modules, except for the builtins' names as described there. `fino::restore_builtins(&lua)` puts the builtins back under their names, for a host that runs separate requests in one VM. If a metatable you gave a library supplies a member through `__index`, a module reads that member once, when it loads. Modules in a VM that is in mlua's sandbox mode keep looking builtins up at run time.

On Apple Silicon, the discount helper was executing natively immediately before and after the arithmetic with codegen enabled. The interpreter produced the same total. A [regression test](crates/fino/tests/milestone.rs) repeats both runs in fresh VMs.

### Measure native codegen throughput

The release benchmark uses the typed line-total transform and its strict Luau discount helper. Rust either calls the exported transform once per row or passes a batch to a Luau loop that calls the same transform. Run on a host with Luau native codegen support. [Benchmark](crates/fino/examples/bench_line_total.rs) · [Luau batch loop](crates/fino/examples/line-total/batch.luau)

```sh
cargo run --release --locked --bin fino -- check crates/fino/examples/line-total/batch.luau
cargo run --release --locked --example bench_line_total
```

Each mode loads the same code in a fresh VM and reuses 4,096 Rust-created row tables with varied prices and quantities. Untimed VM interrupt probes report how the transform, helper, and loop are executing at those checkpoints. The harness removes the probe before 32 warmup passes per workload. Each timed sample transforms 2,097,152 rows. The harness balances measurement order across eight samples per combination, resets totals before each sample, and checks every row's final total afterward. It reports median throughput and the minimum and maximum sample rates.

### Cancel a call and reuse the VM

```sh
cargo run --locked --example embed_interrupt
```

The host installs an `InterruptHandle` on its VM, invokes the saved Luau function inside `interrupt.run`, and supplies a context containing only `io.write_line`. The callback tells the host when the slow call starts so another Rust thread can call `request()`. The host receives an `Interrupted` error, then invokes the same function in the same VM with the same table and gets `count=42`. The example uses channels and does not install signal handlers. An installed handle leaves the VM's interrupt callback unset until a request, an expired deadline or a script's exit is due, so busy Luau does not pay for it. To take the callback back while requests may still arrive, call `interrupt.remove_vm_hook(&lua)` rather than mlua's `remove_interrupt`. [Rust example](crates/fino/examples/embed_interrupt.rs) · [Luau script](crates/fino/examples/embed-interrupt.luau)

## Read lines from the standard library

Import `@fino/fs` and call `fs.read(ctx, path)` for the whole file as one byte string, or `fs.read_lines(ctx, path)` for its lines. `read_lines` returns a dense Luau array of strings. It preserves blank lines and file bytes, treats LF and CRLF as line endings, and returns an empty array for an empty file. It reads the whole file through `ctx.fs.read`. The CLI supplies a disk provider. An embedder can construct a provider with `fino::filesystem` or supply its own table with the same shape. The `@fino/fs-types` import provides the Luau types used to check this contract. Both import names are reserved for Fino's shipped modules. [Fino implementation](crates/fino/stdlib/fs.luau) · [Luau types](crates/fino/stdlib/fs-types.luau) · [Rust example](crates/fino/examples/embed_read_lines.rs)

```sh
cargo build --locked
script=crates/fino/examples/read-lines/main.luau
notes=$(mktemp)
printf 'alpha\r\n\nbeta\n' > "$notes"
target/debug/fino check "$script"
target/debug/fino "$script" "$notes"
cargo run --locked --example embed_read_lines
```

Both runs print `alpha||beta`. The Rust example serves the bytes from memory. The checker follows the imports and checks the call without reading the input file. The provider accepts UTF-8 paths and reports read failures with the path.

Build a standalone executable with `fino build "$script" -o read-lines` or add `--bytecode`. The runner ships the standard-library sources and includes the example's imported modules in either bundle format. The relocated executable needs the input file at runtime. Start it with `-i "$notes"` and use `:source module.read_lines` to see the shipped Luau definition.

## Summarize a directory

The file-summary task imports `@fino/fs` to list entries and `@fino/path` to join a directory with each filename. It reports bytes, LF-delimited lines, and ASCII-whitespace-separated words. Directory mode takes one directory and summarizes its immediate regular files in filename order. It skips entries listed as subdirectories or symlinks. It opens the selected paths after listing them. For explicit files in argument order, use the named `report` task. [Luau script](crates/fino/examples/file-summary/main.luau)

```sh
cargo build --locked
data=$(mktemp -d)
printf 'one two\n' > "$data/notes.txt"
printf 'three' > "$data/more.txt"
script=crates/fino/examples/file-summary/main.luau
target/debug/fino check "$script"
target/debug/fino "$script" "$data"
cargo run --quiet --locked --example embed_file_summary -- "$data"
target/debug/fino task "$script" report "$data/notes.txt"
```

Both directory runs print the same rows and `TOTAL: 13 bytes, 2 lines, 3 words`. The Rust host supplies `ctx.fs`, `ctx.path`, and a checked `ctx.io.write_line` callback. `fs.list` returns a sorted array of tables with `name` and `kind` fields. `path.join` follows the host OS's path rules, including replacing the base when the second path is absolute. Paths and directory entry names must be UTF-8. [Rust host](crates/fino/examples/embed_file_summary.rs)

Start with `-i` to inspect the returned report. After editing a row, call `workspace.refresh()` to recompute totals from the same in-memory rows. `workspace.format()` returns the current text report.

### Summarize files recursively

`fs.glob(ctx, directory, pattern)` returns matching regular file paths in lexical order. Match against paths relative to `directory` using `/` between components. `*`, `?`, and character classes match within a component. A whole `**` component spans any number of directories. Matching is case-sensitive and includes dotfiles. The disk provider skips non-UTF-8 names and entries reported as symlinks below the starting directory. It returns paths joined to the supplied directory in the host OS's format. An unmatched pattern produces an empty array. [Filesystem types](crates/fino/stdlib/fs-types.luau)

```sh
cargo build --locked
data=$(mktemp -d)
mkdir -p "$data/notes/drafts"
printf 'one two\n' > "$data/notes.txt"
printf 'three' > "$data/notes/drafts/more.txt"
printf 'ignored' > "$data/notes/drafts/skip.csv"
target/debug/fino task crates/fino/examples/file-summary/main.luau glob "$data" '**/*.txt'
target/debug/fino crates/fino/examples/file-summary/report.luau "$data" '**/*.txt'
```

Both entries use the same report code and print the same two file rows and `TOTAL: 13 bytes, 2 lines, 3 words`. A Rust host can run either entry with `fino::disk_filesystem` or supply a `ctx.fs.glob` provider that returns file paths. [Named task](crates/fino/examples/file-summary/main.luau) · [Luau script](crates/fino/examples/file-summary/report.luau) · [CLI and embedding tests](crates/fino/tests/file_summary.rs)

## Read environment values and write output

`@fino/env` looks up a variable through `ctx.env`. An absent variable returns `nil` and a defined empty variable returns `""`. Names must be UTF-8. On Unix, values preserve the original bytes. On Windows, values use Rust’s OS-string encoding, and a console stream requires valid UTF-8.

```luau
local env = require("@fino/env")
local io = require("@fino/io")

return {main = function(ctx)
    io.write_line(ctx, env.get(ctx, "FINO_GREETING") or "hello")
end}
```

`io.write_line` and `io.write_error_line` write to stdout and stderr respectively and append a newline. `io.write` writes exactly the supplied bytes to stdout. The CLI provider flushes the stream and reports failures to the script. Embedders can supply matching tables or opt in to `fino::environment` and `fino::standard_io`. The contracts live in `@fino/env-types` and `@fino/io-types`. [Provider contract](crates/fino/stdlib/io-types.luau) · [Embedded checks](crates/fino/tests/environment_io.rs)

### Read standard input

`io.read_line` returns the next input line as bytes in a Luau string. It removes LF or CRLF, preserves an empty line as `""`, and returns `nil` at EOF. The last line can end without a newline.

```luau
local io = require("@fino/io")

return {main = function(ctx)
    local line = io.read_line(ctx)
    if line ~= nil then
        io.write_line(ctx, line)
    end
end}
```

For a binary pipe, `io.read(ctx, maxBytes)` returns a nonempty string of at most `maxBytes` or `nil` on EOF. Pass an integer from 1 through 16,384. A short read can return as soon as bytes arrive, while the writer is still open. CR, LF, NUL and invalid UTF-8 are preserved. A terminal's configured line discipline still applies. Byte reads, line reads and piped REPL commands consume the same buffered input. An embedding host that grants binary input supplies `ctx.io.read(maxBytes)` with these semantics. [Binary copy example](crates/fino/examples/stdio-bytes.luau) · [Runtime comparison](docs/runtime-compatibility.md#terminal-input)

A piped REPL and its scripts take turns reading the same stream. In a terminal, the script reads from stdin during evaluation, and the editor handles commands when control returns to the prompt. On Unix, Ctrl-C interrupts a waiting read and leaves a live REPL usable. On Unix, a script read from a terminal reopens the stdin device for interruptible reads, so the device must be accessible to the runner. An embedded host supplies `ctx.io.read_line` to choose the input source. [Input contract](crates/fino/stdlib/io-types.luau) · [CLI and embedding tests](crates/fino/tests/input.rs)

## Transform dense arrays

`@fino/array` provides `array.map(f, values)` and `array.filter(pred, values)` for dense, 1-based Luau arrays. Both visit elements in order and return fresh outer tables. A filtered row is the original Luau table. Mapping can return the same row or a different value. Each map call uses the callback's first result and raises an error if that result is `nil`. Filtering retains an element when the predicate's first result is truthy. [Array implementation](crates/fino/stdlib/array.luau)

```luau
local array = require("@fino/array")
local evens = array.filter(function(n: number) return n % 2 == 0 end, {1, 2, 3, 4})
local result = array.map(function(n: number) return n * 10 end, evens)
print(table.concat(result, ", "))
```

This prints `20, 40`. The checker infers the callback's element type and the result's element type. [Checker and Rust embedding tests](crates/fino/tests/array.rs)

### Group and sort rows

`array.group_by(keyFor, values)` returns a new table of dense arrays. Each group keeps its rows in input order. The key function's first result must be a valid Luau table key. `array.sort(before, values)` returns a shallow sorted copy. The comparator returns true when its first argument belongs before its second. Equal elements have unspecified order, as in Luau's `table.sort`. Both helpers retain the original row values.

```luau
local array = require("@fino/array")
type Row = {kind: string, price: number}
local rows = {{kind = "tea", price = 7}, {kind = "coffee", price = 4}, {kind = "tea", price = 2}}
local grouped = array.group_by(function(row: Row) return row.kind end, rows)
local sorted = array.sort(function(a: Row, b: Row) return a.price < b.price end, grouped.tea)
print(sorted[1].price)
```

This prints `2`. The checker infers the key and row types for grouping. Sorting uses an explicit Luau generic to connect the comparator's argument types with the array's element type. [Grouping source](crates/fino/stdlib/array.luau) · [Sorting source](crates/fino/stdlib/array-sort.luau)

## Encode and decode JSON

`@fino/json` works in the CLI, in an embedded Fino module, and in standalone executables. An empty table encodes as `{}`. Use `json.array()` to create an empty array or `json.array(values)` to make a shallow array copy. Decoded arrays retain their array shape when emptied. `json.null` preserves null fields and array positions. Luau `nil` means absence.

```luau
local json = require("@fino/json")
print(json.encode(json.array()))
print(json.encode(json.decode("{}")))
print(json.encode(json.decode("[null,{},[],false]")))
```

The three lines are `[]`, `{}`, and `[null,{},[],false]`. Objects use UTF-8 string keys and arrays use dense indices starting at 1. The encoder rejects cycles, holes, mixed table keys, invalid UTF-8, and unsupported values. Numbers must be finite. Integral values must be within ±9,007,199,254,740,991. Fractional numbers use ordinary floating-point precision.

Each operation handles one complete document, up to 16 MiB and 127 nested containers. The checker treats decoded data as `unknown`. Syntax and data errors raise runtime errors. Duplicate object keys use the last value when decoding, and encoded object key order is unspecified. [JSON tests](crates/fino/tests/json.rs)

## Encode and decode CSV

`@fino/csv` exposes `encode(rows)` and `decode(text)` in Luau. Rows and fields use dense, 1-based arrays, and each field is a Luau byte string. Supply a header as the first row when you need one. Decoding returns it alongside the other rows. Convert numbers to strings when building a report. [Typed module](crates/fino/stdlib/csv.luau)

The writer quotes every field, doubles embedded quotes, and ends records with CRLF. An empty document encodes as an empty string. Each encoded row must contain at least one field, and rows can have different widths. The reader accepts LF and CRLF and skips blank lines outside quoted fields. [Codec tests](crates/fino/tests/csv.rs)

If a quoted field remains open at the end of input, the reader accepts the field through EOF. It keeps line breaks and commas inside the field, even when the next line looks like another record. For example, `csv.decode('a,"b\nc,d\n')` returns `{{"a", "b\nc,d\n"}}`. Closing the quote in `'a,"b"\nc,d\n'` yields two records. Validate input separately when your workflow must reject malformed CSV.

### Write file-summary as CSV

```sh
cargo build --locked
data=$(mktemp -d)
mkdir "$data/notes"
printf 'one two\n' > "$data/first, draft.txt"
printf 'three' > "$data/notes/more.txt"
target/debug/fino task crates/fino/examples/file-summary/main.luau csv "$data" '**/*.txt' > "$data/task.csv"
target/debug/fino crates/fino/examples/file-summary/report.luau --csv "$data" '**/*.txt' > "$data/script.csv"
cmp "$data/task.csv" "$data/script.csv"
```

Both entries write `file, bytes, lines, words` columns, the sorted file rows, and a final `TOTAL` row. They use `io.write` to send the complete CSV document to stdout. A Rust host can supply a `ctx.io.write` callback to capture the same bytes. [Named task](crates/fino/examples/file-summary/main.luau) · [Luau script](crates/fino/examples/file-summary/report.luau) · [CLI and embedding tests](crates/fino/tests/file_summary.rs)

## Encode and decode TOML

`require("@fino/toml").decode(text)` takes a UTF-8 TOML document up to 16 MiB and returns a `toml.Document` in the CLI or a caller-owned VM. TOML tables use string keys, arrays use dense 1-based indices, and arrays of tables follow the same rules. The exported `toml.Value` type covers tables, arrays, booleans, numbers and strings. A missing key reads as `nil`. Within each assignment, the decoder accepts up to 64 levels of keys and array elements, counting from the current table header. A header can contain up to 64 key components. [Typed module](crates/fino/stdlib/toml.luau)

```luau
--!strict
local toml = require("@fino/toml")
local config = toml.decode("port = 8080")
local port = config.port
assert(type(port) == "number")
print(port + 1)
```

Local dates, local times, local date-times and offset date-times become strings with the exact spelling in the source, including fractional seconds and offsets. Integers must be within ±9,007,199,254,740,991. Floats use binary64 precision and accept TOML's explicit infinities and NaNs. A finite literal that overflows binary64 raises an error. Use `pcall` to catch decode errors. Syntax diagnostics include a 1-based line and column when the parser supplies a location. [CLI and embedding tests](crates/fino/tests/toml.rs) · [Pinned runtime comparison](docs/runtime-compatibility.md#toml-decoding)

### Write a configuration

`toml.encode(document)` accepts a root table with UTF-8 string keys and returns a TOML string. Annotate a configuration as `toml.Input` to check its field values during construction. Nested string-keyed tables become inline tables and dense, 1-based arrays retain their order. An empty table encodes as `{}`. Use `toml.array()` for an empty array or `toml.array(values)` for a shallow array copy. Decoded arrays keep their shape, including when emptied.

```luau
--!strict
local toml = require("@fino/toml")
local tags: {string} = {}
local config: toml.Input = {
    release = toml.datetime("2026-12-10"),
    label = "2026-12-10",
    tags = toml.array(tags),
}
print(toml.encode(config))
```

`toml.datetime(text)` validates a local date, time, date-time or offset date-time and retains its spelling in a read-only `.text` field. The encoder emits this value as a TOML literal. Ordinary strings always encode as strings. To retain a decoded field’s TOML date type when writing it again, pass its string through `toml.datetime`.

Integral Luau numbers within the safe integer range encode as TOML integers. Other numbers, including negative zero, infinities and NaN, encode as floats. The encoder accepts 64 levels from the root and writes at most 16 MiB. Cycles, mixed keys, sparse arrays, invalid UTF-8 and unsupported value types raise errors. Repeated references to an acyclic table encode its contents at each occurrence. Key order is unspecified. [Strict encoding fixture](crates/fino/examples/runtime-compat/fino-toml-encode.luau)

## Read YAML configuration

`require("@fino/yaml").decode(text)` reads one UTF-8 document up to 16 MiB and returns a `yaml.Value`. The root can be a mapping, sequence or scalar. A mapping uses the decoded text of each scalar key, including numeric-looking keys. Sequences use dense 1-based indices. The frozen singleton `yaml.null` represents explicit nulls and empty nodes, including sequence elements. Compare it by identity. A missing key reads as `nil`. [Typed module](crates/fino/stdlib/yaml.luau) · [Strict fixture](crates/fino/examples/runtime-compat/fino-yaml.luau)

Plain values accept `true`, `false`, `null` and their title-case and uppercase forms, plus `~` for null. Signed decimal integers and unsigned `0x` hexadecimal and `0o` octal integers must be within ±9,007,199,254,740,991. Decimal fractions and exponent notation use finite Luau numbers. Source text uses YAML’s printable character set, including inside quotes. Double-quoted escapes can express control characters. Quoted and block scalars produce strings. Other plain text, including dates and `on`, stays text.

The decoder accepts up to 64 nested collections. It rejects duplicate keys, complex keys, anchors, aliases, explicit node tags and additional documents. A syntax or representation error includes a one-based line and character column. Empty or comment-only input requires an explicit document marker or a value. Empty sequences and mappings are both ordinary empty Luau tables. [Runtime comparison](docs/runtime-compatibility.md#yaml-decoding)

## Find a regular-expression match

`require("@fino/regex").find(pattern, text)` returns the first match as a read-only record with `text`, `start` and `finish` fields, or `nil` on a miss. The positions are one-based UTF-8 byte indices, both inclusive, so `string.sub(text, match.start, match.finish)` returns the matched text. For an empty match, `finish == start - 1`. [Strict example](crates/fino/examples/runtime-compat/fino-regex.luau) · [CLI and embedding tests](crates/fino/tests/regex.rs)

Each call compiles a Rust regex and searches one UTF-8 string. Unicode classes, alternation and inline flags are supported. Backreferences, look-around and malformed syntax raise errors. Limits are 4 KiB of pattern text and 1 MiB of input text. The approximate compiled-size limit is 4 MiB for inputs through 256 KiB, then decreases inversely with the input length to 1 MiB at maximum input size. Fino checks for interruption around compilation and search. [Pattern syntax](https://docs.rs/regex/1.13.2/regex/#syntax) · [Pinned runtime comparison](docs/runtime-compatibility.md#regular-expression-matching)

## Convert timestamps

`require("@fino/time").parse_rfc3339(text)` returns signed Unix milliseconds. `format_rfc3339(millis)` returns a UTC timestamp with uppercase `T` and `Z`, omitting zero fractional seconds and trimming trailing fractional zeros. Both operations are deterministic in the CLI and a caller-owned VM.

```luau
local time = require("@fino/time")
local millis = time.parse_rfc3339("1969-12-31T18:59:59.999-05:00")
assert(millis == -1)
assert(time.format_rfc3339(millis) == "1969-12-31T23:59:59.999Z")
```

The accepted RFC 3339 profile uses a four-digit year, a `T` or `t` separator, seconds from 00 to 59, an optional fraction of one to three digits, and a required `Z`, `z` or numeric offset. Maximum input length is 29 bytes. A `-00:00` offset identifies the same instant as UTC. The UTC result must fall in years 0000 through 9999. Formatting accepts finite integral milliseconds in that same range. [Timestamp grammar](https://www.rfc-editor.org/rfc/rfc3339#section-5.6) · [Strict fixture](crates/fino/examples/runtime-compat/fino-time.luau)

## Encode binary strings as Base64

`require("@fino/base64").encode(bytes)` accepts up to 3 MiB of arbitrary Luau string bytes and returns standard RFC 4648 Base64 text. The encoder uses the `+` and `/` alphabet, writes the required `=` padding and omits line breaks. `decode(text)` accepts up to 4 MiB of canonical encoded text and returns the original bytes, including NUL and invalid UTF-8. Empty strings round-trip.

```luau
local base64 = require("@fino/base64")
local bytes = string.char(0, 255, 254, 251)
assert(base64.encode(bytes) == "AP/++w==")
assert(base64.decode("AP/++w==") == bytes)
```

Missing or excess padding, whitespace, nonalphabet characters and nonzero unused bits in the final group raise errors. Luau callers with a buffer can convert it with `buffer.tostring` or wrap decoded bytes with `buffer.fromstring`. [RFC 4648](https://www.rfc-editor.org/rfc/rfc4648#section-4) · [Strict fixture](crates/fino/examples/runtime-compat/fino-base64.luau)

## Compress gzip data

`require("@fino/gzip").compress(bytes)` returns one gzip member. It accepts up to 4 MiB of Luau string bytes, including empty strings, NUL and invalid UTF-8. `decompress(stream)` accepts up to 5 MiB of compressed data and returns up to 4 MiB of raw bytes across all members. [RFC 1952](https://www.rfc-editor.org/rfc/rfc1952) · [Strict fixture](crates/fino/examples/runtime-compat/fino-gzip.luau)

```luau
local gzip = require("@fino/gzip")
local parts = gzip.compress("first") .. gzip.compress(string.char(0, 255))
assert(gzip.decompress(parts) == "first" .. string.char(0, 255))
```

The decoder verifies each member’s CRC32 and uncompressed size before returning the complete result. An empty input stream, truncated member, damaged trailer or trailing nonmember bytes raises an error. An encoded empty member decompresses to an empty string. Optional filename and comment header fields may each contain up to 65,535 bytes.

## Compute a SHA-256 checksum

`require("@fino/hash").sha256(bytes)` returns the 64 lowercase hexadecimal digits of the SHA-256 digest. It hashes up to 16 MiB of Luau string bytes, including NUL and invalid UTF-8, and checks for interruption every 64 KiB. Pass `buffer.tostring(data)` to hash a Luau buffer. [SHA-256 specification](https://csrc.nist.gov/pubs/fips/180-4/upd1/final) · [Strict fixture](crates/fino/examples/runtime-compat/fino-hash.luau)

```luau
local hash = require("@fino/hash")
assert(hash.sha256("abc") == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
```

## Compose named tasks

The toolkit task file publishes three named tasks. `files` lists the immediate regular files in one directory. `stats` summarizes explicit file paths in argument order. `report` passes the list of paths from `files` to `stats`. A standalone build runs the same composed report as its default entry. [Task file](crates/fino/examples/toolkit-tasks.luau)

```sh
cargo build --locked
data=$(mktemp -d)
printf 'one two\n' > "$data/notes.txt"
printf 'three' > "$data/more.txt"
script=crates/fino/examples/toolkit-tasks.luau
target/debug/fino check "$script"
target/debug/fino task "$script" files "$data"
target/debug/fino task "$script" stats "$data/notes.txt"
target/debug/fino task "$script" report "$data"
target/debug/fino "$script" "$data"
```

Each task invocation emits one JSON document. Both report forms produce totals of 13 bytes, 2 lines, and 3 words. A report for an empty directory has `"files":[]` and zero totals. Rust hosts can call the same `tasks.NAME(ctx, argv)` functions with their own providers and use the returned data directly.

The runner forwards every argument after the task name. For `stats`, names such as `--help` and `--` are literal file paths. An unknown task, a missing directory, or an unreadable file produces a stderr diagnostic and a nonzero exit status. Listing and reading finish before the task writes its JSON report. [CLI and embedding tests](crates/fino/tests/toolkit_tasks.rs)

## Run project tasks

Fino searches from the current directory up for the nearest `fino.toml`. Run `fino tasks` to list names and descriptions in lexical order. Each task occupies one line, with line breaks and control characters in descriptions escaped. Listing reads the manifest without opening task files or creating a Luau VM. [Example manifest](crates/fino/examples/project-tasks/fino.toml)

```sh
cargo build --locked
runner="$PWD/target/debug/fino"
cd crates/fino/examples/project-tasks
"$runner" tasks
"$runner" tasks run report --help -- "two words"
```

The example's `report` task runs a check script, a line-count task, and then its own Luau function. The count also depends on the check, so the run exercises a shared dependency. The final line is `--help|--|two words`. [Luau script](crates/fino/examples/project-tasks/verify.luau) · [Module tasks](crates/fino/examples/project-tasks/report.luau)

A sole `--help` or `-h` after `tasks run` or `tasks watch` prints command usage. To select a task with either name, put `--` before the action, as in `fino tasks -- run --help` or `fino tasks -- watch -h`. With `fino tasks run -- --help`, the selected task is `--` and its first argument is `--help`. Fino passes every argument after the selected name to the task literally.

```toml
version = 1

[tasks.report]
description = "Run the check and line count, then report."
file = "report.luau"
task = "finish"
depends = ["check", "count"]
```

Fino resolves `file` relative to the manifest directory. Use trusted project files. Paths may include parent components, and Fino rejects absolute paths. A file can be a top-level Luau script or a module. A module runs its `main` by default. Set `task` to select an export from its `tasks` table. A task with dependencies can omit `file` to act as a group.

Fino resolves the selected dependency graph before running any code. It reports missing dependencies and cycles, runs dependencies in the order they are declared, and runs each task once per invocation. Tasks share one VM and host context, start from the manifest directory, and stop at the first raised error. Only the selected task gets the literal command-line arguments. Dependencies get an empty array, and groups take no arguments. [Integration tests](crates/fino/tests/project_tasks.rs)

```sh
"$runner" tasks watch report --help -- "two words"
```

`fino tasks watch` validates the manifest and task graph, then runs the task immediately. It watches the selected manifest and source files with extensions `.luau` and `.lua` under the manifest directory. Save a watched source such as `verify.luau` or the manifest to rerun the graph after editing an external task file. Edits during a run are coalesced, and each run rereads the manifest and starts a fresh VM so imports reflect the current files. Once watching starts, an invalid manifest or a task failure prints a diagnostic and waits for the next edit. On Unix, press Ctrl-C to stop watching and cancel an active run.

Keep generated source files outside the project directory to prevent builds from triggering themselves. After moving a directory, save a source file or the manifest to trigger a rebuild if the watcher reports only the directory change.

[Watch a project task and recover from an error](docs/project-task-watch.md)

## Test a Luau project

`fino test` discovers `*.test.luau` files recursively from the nearest project manifest, or from the current directory when no manifest exists. The scan skips symlinks and `.git`. Pass a directory to search there or a `.luau` file to run just that suite. Relative CLI paths resolve from your current directory. With a manifest, the tests themselves run from the project root. Each test file returns a table of named functions. A function receives the standard CLI context, and it passes if it returns without raising an error. Suites get fresh VMs, and cases within a suite share their VM. [Example suite](crates/fino/examples/reference-project/tests/lines.test.luau)

```luau
--!strict
local test = require("@fino/test")

return {
    ["preserves order"] = function()
        test.equal(table.concat({"tea", "coffee"}, ","), "tea,coffee")
    end,
    ["rejects a missing name"] = function()
        test.throws(function() error("name required") end, "name required")
    end,
}
```

`equal(actual, expected)` compares plain tables and buffers by content and every other value with `==`. The error gives the path of the first difference, for example `.rows[2].name: expected "b" (string), got "c" (string)`. Key order does not matter, cyclic tables are handled, and long values and paths are shortened. A table with a metatable compares with `==`, so it equals only itself unless the metatable has `__eq`. A field set to `json.null` differs from a missing field. An empty JSON array equals an empty object. Tables used as keys compare by identity, and a table equals itself even when it contains NaN. Use `assert(rawequal(a, b))` to check that two values are the same table or buffer. `throws` checks that the callback raises and can match literal text in the error. Use `--filter TEXT` to select tests by a case-sensitive substring of `file::name`. The runner executes the top level of each discovered suite to find its cases and reports any suite load errors, even when the filter would skip all of its cases. Results are ordered by file and case name.

`--json` writes a report to stdout on completion, with `passed`, `failed`, `tests`, and `suite_errors`. Each case has a `file`, `name`, and `status`, with an `error` on failure. Test logs from `print` and the standard I/O provider go to stderr. On Unix, stderr also receives native output and inherited subprocess logs. The exit status is `0` when all selected tests pass, `1` for a test or suite failure, and `2` when nothing matches or the command arguments or scan fail. On Unix, Ctrl-C exits with `130`.

With `fino` on `PATH`, start at the checkout root and run one case from the line-count reference project's `src` directory.

```sh
(
  cd crates/fino/examples/reference-project/src || exit 1
  fino test --filter 'tests/lines.test.luau::counts the sample' --json
)
```

Fino finds `../fino.toml` and reports the file relative to the project root. The filter spans the `::` separator and matches only `counts the sample file`.

```json
{"passed":1,"failed":0,"tests":[{"file":"tests/lines.test.luau","name":"counts the sample file","status":"passed"}],"suite_errors":[]}
```

Change `sample` to `Sample` to try a filter that matches zero cases. Fino exits with status `2` and prints `{"passed":0,"failed":0,"tests":[],"suite_errors":[]}`. With the original filter, omitting `--json` prints a `PASS` line followed by `1 passed, 0 failed, 0 suite errors`.

The full line-count example checks the input in a dependency task and prints the count from a shared Luau module.

```sh
cd crates/fino/examples/reference-project
fino tasks
fino tasks run report
fino check main.luau
fino check tests/lines.test.luau
fino test --json
fino tasks watch report
```

The report prints `sample.txt: 2 lines`. While watch is running, change the word `lines` in the output format in `main.luau` to `rows` and save. The task graph runs again and prints `sample.txt: 2 rows`. [Reference project](crates/fino/examples/reference-project)

On Unix, use `fino debug --stdio` with a DAP client to launch the same `main.luau`. Set a breakpoint at `src/lines.luau:5`, inspect `breaks`, and continue to the report. [Debugger setup](docs/debugger-workflow.md#debug-the-project-with-fino)

## Report Git status from the CLI and Rust

The Git status example uses `@fino/process`, parses Git porcelain, and groups entries by directory. The workspace holds raw paths, and the report percent-escapes bytes such as spaces, newlines, and literal `%` characters so each row occupies one line. [Luau entry](crates/fino/examples/git-status/report.luau) · [Git porcelain v2 format](https://git-scm.com/docs/git-status#_porcelain_format_version_2)

On Unix with Git on `PATH`, pass a repository directory to the default entry or the `status` task. With no directory argument, the report uses the current working directory.

```sh
cargo build --locked
script=crates/fino/examples/git-status/report.luau
target/debug/fino check "$script"
target/debug/fino task "$script" status .
target/debug/fino -i "$script" .
```

`run(ctx, argv, options)` from `@fino/process` delegates to the process provider in `ctx`. Its options include working directory, environment overrides, byte input, stream modes, a capture limit, and a deadline. Captured output is a byte string. An inherited stream has no output field in the result. A nonzero child exit is a result with an exit status. Failures such as inability to start the child raise an error. The standard process provider runs on Unix. [Process module and types](crates/fino/stdlib/process.luau)

In the REPL, `workspace.format()` formats the current rows. `workspace.refresh()` reruns Git and updates the same workspace table after the command and parser succeed. A Rust host can load the same entry into its own VM and supply `ctx.process.run` and `ctx.io.write_line`. The integration tests exercise the standard process provider and a replay of its recorded response. [CLI and embedding tests](crates/fino/tests/git_status.rs)

If Git is still running when you press **Ctrl-C**, the REPL cancels the command and returns to the prompt. You can format the previous report or call `workspace.refresh()` again. The interrupted refresh test checks that Git has exited, the previous groups and user-added fields survive, and a later refresh picks up a new file. [REPL integration test](crates/fino/tests/git_status.rs)

## Stream a command with a deadline

Set `stdout` or `stderr` to `"inherit"` to send that stream directly to the host's OS descriptor as the child writes. Each stream defaults to `"capture"`. The Luau task runs a shell command with a deadline, then the dependent task reports completion. [Luau script](crates/fino/examples/process-deadline/stream.luau)

```sh
cargo build --locked
runner="$PWD/target/debug/fino"
cd crates/fino/examples/process-deadline
"$runner" tasks run stream
FINO_DEMO_TIMEOUT_MS=200 "$runner" tasks run stream
```

In the first run, the child prints its start lines, waits a second, and prints its finish line before the next task. In the second, the child's start lines still arrive live. The deadline stops that task and the command exits with status 1 before the completion task runs.

`timeout_ms` is an optional positive integer in milliseconds. The monotonic clock starts after spawn and includes capture draining. Fino checks for completion when each poll wakes before testing the deadline. On expiry, Fino kills the still-owned process group and reaps the direct child before raising a `ProcessError` with kind `"timeout"`. If the direct child was already reaped, Fino closes any remaining capture pipes. A Rust embedder can read the partial captured bytes with `ProcessError::partial_output()`. The wall time includes spawn and OS cleanup. [Live streaming and cleanup tests](crates/fino/tests/unix_process.rs)

## Discover and call MCP tools over stdio

Build with the optional `mcp` Cargo feature, then pass `--mcp` before the script or `check` subcommand to enable the `@fino/mcp` import. The file-summary example starts a Unix stdio server, discovers `file_summary` and its schemas, and calls it with a filename.

```sh
cargo build --locked --features mcp
runner="$PWD/target/debug/fino"
example="$PWD/crates/fino/examples/mcp-file-summary"
fixture=$(mktemp -d)
printf 'one two\n\nlast word' > "$fixture/notes.txt"

"$runner" --mcp check "$example/client.luau"
"$runner" --mcp "$example/client.luau" "$runner" "$fixture" "$example/tool.luau" notes.txt
```

The client prints the discovered definition and a result with `structuredContent` equal to `{"file":"notes.txt","bytes":18,"lines":3,"words":4}`. The stdio launcher can also be used directly as `fino --mcp mcp serve --root DIRECTORY TOOL`. It loads one local module exporting `tool` (name, description, input schema, and output schema) and `run(args, ctx)`. The example's filesystem provider reads one regular file by basename from the configured root, with a 1 MiB limit and symlink traversal disabled. The launcher gives each tool invocation a five-second Luau execution deadline and sends script output and handler diagnostics to stderr. [Luau client](crates/fino/examples/mcp-file-summary/client.luau) · [Tool](crates/fino/examples/mcp-file-summary/tool.luau)

Use `mcp.with_stdio(ctx, {command = executable, args = argv}, callback)`. The callback gets `list_tools()` and `call_tool(name, arguments)`. The server validates inputs and structured results against the tool's schemas. A tool failure is returned in the result's `isError` field. Provider and protocol failures raise a script error. After catching one with `pcall`, `mcp.failure(ctx, err)` returns a kind, message, and the JSON-RPC error code when available. A Rust host can downcast to `fino::mcp::McpError`.

Initialization, discovery, and each call have a 10-second default budget. Pass an optional settings table after the session callback to set `timeout_ms` to a positive integer or register `on_progress`. An earlier host operation deadline wins. The progress callback receives updates for the active tool call, including its progress token, current value, and optional total and message. Bursts can coalesce into the latest update. The callback runs on the VM thread and cannot call back into the same connection. The launcher closes the child and expires the client when the session callback returns or raises.

Rust hosts enable the Cargo feature and call `fino::mcp::install(&lua, &ctx, interrupt.clone())` before loading the script. They can check its imports with `fino::mcp::check_file`. The provider is synchronous and runs on the VM's thread. On a Tokio host, drive the VM from a dedicated thread outside the async runtime. [MCP module](crates/fino/stdlib/mcp.luau) · [CLI and Rust host parity tests](crates/fino/tests/mcp.rs)

### Serve the same tool over Streamable HTTP

Add `--http 127.0.0.1:0` to bind an ephemeral loopback port. The server prints its `/mcp` URL on stdout. Pass that URL to `mcp.with_http(ctx, url, callback, settings?)`, which uses the same client, timeout, progress, and error interfaces. HTTP accepts a request budget of up to 30 seconds and gives session teardown its own short budget. The Unix launcher accepts loopback IP addresses and preserves Host and Origin validation.

```sh
"$runner" --mcp mcp serve --http 127.0.0.1:0 --root "$fixture" "$example/tool.luau"
# In another terminal, use the endpoint printed by the server.
"$runner" --mcp "$example/http-client.luau" "$endpoint" notes.txt
```

The HTTP client connects directly to the supplied URL with redirects disabled. The same file-summary call returns the same discovery and result fields over both transports. [HTTP client example](crates/fino/examples/mcp-file-summary/http-client.luau) · [Transport parity tests](crates/fino/tests/mcp_http.rs)

### Generate a typed Luau wrapper

Use the `runner`, `example`, and `fixture` paths from the previous example. The generator accepts a tool name followed by the stdio server command and its arguments. It reads the live input and output schemas from `tools/list` and writes a strict Luau module.

Pass `TOOL_NAME --http ENDPOINT` to generate from Streamable HTTP. The batch file-summary tool exercises an input array, an output array of typed records, and an optional result field. Author tools with `json.array(rows)` when an empty array needs to stay `[]` over the wire. When discovery omits an output schema, the generated wrapper returns an object with unknown field values and still checks for object-shaped structured content. [Batch file-summary tool](crates/fino/examples/mcp-file-summary/batch-tool.luau)

```sh
generated=$(mktemp)
"$runner" --mcp "$example/generate-wrapper.luau" file_summary \
    "$runner" --mcp mcp serve --root "$fixture" "$example/tool.luau" > "$generated" &&
    mv "$generated" "$example/file-summary-tool.luau"

"$runner" --mcp check "$example/typed-client.luau"
"$runner" --mcp "$example/typed-client.luau" "$runner" "$fixture" "$example/tool.luau" notes.txt
```

The caller gets `Args` with a required string `file` and `Output` with numeric `bytes`, `lines`, and `words`. Change the filename argument in the caller to `42` and `fino check` flags the number in the original source. The wrapper raises tool errors and checks the types of fields in the response before returning it. [Generator](crates/fino/examples/mcp-file-summary/generate-wrapper.luau) · [Generated wrapper](crates/fino/examples/mcp-file-summary/file-summary-tool.luau) · [Luau caller](crates/fino/examples/mcp-file-summary/typed-client.luau)

The generator supports closed object inputs with required or optional scalar fields, optional nullable scalars, and arrays of scalars or string enums. Omitted fields stay absent, and empty arrays are sent as `[]`. Published output schemas support closed records with scalar, array, and nested object fields. Integer fields use Luau `number`. The wrapper checks that integer results are whole numbers, and the server validates schema refinements such as `minLength` and `minimum`.

### Publish a local tool artifact

`mcp publish` checks the tool and packages its literal runtime imports into a source-only artifact. `mcp inspect` reads the tool name, schemas, module inventory, declared capabilities, and source checksum directly from the manifest. Publication requires a new output path and a repeatable tool definition.

```sh
"$runner" --mcp mcp publish --fs-read "$example/batch-tool.luau" -o batch.finomcp
"$runner" --mcp mcp inspect batch.finomcp
"$runner" --mcp mcp serve --root "$fixture" --artifact batch.finomcp
```

Run `fino --mcp mcp serve --help`, `fino --mcp mcp publish --help`, or `fino --mcp mcp inspect --help` for command-specific usage. Each also accepts `-h`. To inspect an artifact named `--help` or `-h`, pass its path as `./--help` or `./-h`.

Copy the artifact to another workspace and use it with an MCP-enabled Fino runner over stdio or loopback HTTP. The filesystem root is granted at serve time, so each workspace can supply its own input directory. A package declaring `read_file` through `--fs-read` requires `--root`. The grant allows reads of regular files by basename, with the same limits as source tools. The SHA-256 identifies the packaged source bytes. [Relocation and grant tests](crates/fino/tests/mcp_publish.rs)

For offline execution, configure `fino --mcp mcp serve-offline` as the stdio server for the published artifact. The launcher verifies a digest-pinned Smol pack and stages the files listed with `--input`. Clients discover and call the tool over the same MCP interface. [Offline artifact workflow](docs/execution-providers.md#serve-a-published-artifact-offline)

## Development

```sh
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
```

On Unix, the relocated-terminal tests use Python 3 to drive a pseudoterminal.

Use the [read-only PR review queue](docs/pr-review-queue.md) to see which Fino pull requests need attention and check a decision against the current commit.

The runtime is in `crates/fino`. The optional Lua source converter is in `crates/fino-convert`.

Taro is a separate Lisp-to-Luau compiler whose output can use the Fino runner and libraries. [Language boundary and history](docs/runtime-plan.md#language-boundary)

## License

Fino-owned work is available under the [MIT License](LICENSE-MIT) or the
[Apache License, Version 2.0](LICENSE-APACHE), at your option. Third-party
components retain their own licenses.
