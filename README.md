# Fino

Fino is a standalone Luau runtime for scripting, project automation, and agent tools. It includes a CLI and REPL, typed standard libraries, Rust embedding, project tasks, standalone builds, and opt-in MCP over stdio. The [runtime roadmap](docs/runtime-plan.md) tracks Lune and Lute compatibility, Bun-style workflows, and agent namespaces.

Fino also runs a Clojure-inspired Lisp that compiles to Luau and shares the VM and toolkit. Its language and compiler work has a [dedicated epic](https://github.com/joshrotenberg/fino/issues/16). For examples of bindings, multiple returns, and macros, see [Writing Fino Lisp](docs/language.md).

## Run a script

Build from the root of this checkout with Rust and Cargo. The runner embeds Luau 0.748 and its analyzer, so `fino check` works with the installed Fino binary. [Analyzer version and parity](docs/language.md#analyzer-version-and-parity)

```sh
cargo build --locked
```

### Run top-level Luau

Put `-- fino: script` at the top of a `.luau` file, after any leading Luau directives such as `--!strict` and `--!native`. The runner calls the chunk with the host context and a 1-based array of script arguments. Pass the chunk's `...` to `host.arguments` from `@fino/host` to bind both values with their CLI types.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

local message = if #argv == 0 then "hello, Luau" else table.concat(argv, "|")
io["write-line"](ctx, message)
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

In Rust, `fino::load_entry(&lua, path)` returns an `Entry::Script(function)` for a top-level script. It compiles the chunk without running it. Call `function.call::<mlua::Value>((&ctx, &argv))` in the same VM to run it with your providers and get the first returned value. Provide the services the script uses. If you change a loaded module into a script on disk, use a fresh VM to pick up the change. [Rust and CLI tests](crates/fino/tests/script.rs)

### Run a Fino Lisp module

```sh
script=crates/fino/examples/line-total/main.clj
target/debug/fino check "$script"
target/debug/fino "$script" coffee
target/debug/fino emit "$script"
```

The script prints `coffee 18.00`. It imports a thread-last macro written in Fino and a discount function written in strict Luau. The type hint refers to the same `Row` type that the Luau library exports. [Script](crates/fino/examples/line-total/main.clj) · [Macro](crates/fino/examples/line-total/flow.clj) · [Luau module](crates/fino/examples/line-total/rows.luau)

```clojure
(fn [^rows.Row row]
  (->> row (rows.discount 10)))
```

`emit` shows the expanded call as `rows.discount(10, row)`. Changing `10` to `"ten"` makes `check` underline the string in the original pipeline. Checking expands macros and analyzes relative imports without running the application entry or its subprocesses.

A module exports a table. The CLI calls `main(ctx, argv)` by default or a named function in its `tasks` table. The program owns its output. Arguments after the file or selected task name pass through verbatim.

```sh
target/debug/fino task "$script" echo-args --help --
target/debug/fino task "$script" exit-code /bin/sh -c 'exit 7'
```

The first command prints `--help|--`. On Unix, the second prints `7`, the child's exit status. The example supplies a Luau declaration for the process API it uses. A host can inject its own context with that shape. [Context type](crates/fino/examples/line-total/host.luau)

### Evaluate inline and save a script

Use `fino --lang luau -e SOURCE` to evaluate Luau inline. The shorter `fino -e SOURCE` evaluates Fino Lisp. Arguments after the source become the script's 1-based `argv` array. Fino Lisp binds `ctx` and `argv` in the script. Luau receives the same pair through `...` and can bind it with `host.arguments(...)`.

```sh
fino --lang luau -e 'return 20 + 22'
fino -e '(+ 20 22)'
```

Both print `42`. Save the same source as `.fino` or `.luau` under a first line of `#!/usr/bin/env fino`. On Unix, put `fino` on `PATH` and make the script executable to run it directly. Fino Lisp `.fino` files are top-level scripts, and the shebang selects top-level execution for `.luau` files. A shebang on a `.clj` module invokes its exported `main`.

Inline imports resolve from the working directory, and saved script imports resolve beside the script. Inline commands and direct script invocations print their first non-nil result using Luau's `tostring`. With `-i` that result becomes the live REPL `workspace`. Use `fino check -e SOURCE` or `fino check --lang luau -e SOURCE` to check inline code. Saved file diagnostics count the shebang as line 1.

From the file-summary example directory, pass the same file to the inline and saved forms.

```sh
file=$(mktemp)
printf 'one two\n' > "$file"
fino -e "$(tail -n +2 summary.fino)" "$file"
fino summary.fino "$file"
fino --lang luau -e "$(tail -n +2 summary.luau)" "$file"
fino summary.luau "$file"
```

The four commands print the same byte, line, and word counts. The example files are executable and can also be run as `./summary.fino "$file"` and `./summary.luau "$file"`. [Fino Lisp script](crates/fino/examples/file-summary/summary.fino) · [Luau script](crates/fino/examples/file-summary/summary.luau) · [Parity tests](crates/fino/tests/inline.rs)

### Read a mixed-language stack trace

```sh
script=crates/fino/examples/type-exports/runtime-error.luau
target/debug/fino check "$script"
target/debug/fino "$script"
```

The strict Luau caller passes a numeric quantity of `-1`, and the Fino row mapper raises a runtime error at `rows.clj:9`. The trace includes the original Fino callback and map lines along with the handwritten caller frames at `runtime-error.luau:5` and `runtime-error.luau:11`. CLI and REPL traces use the source locations saved when each function was compiled. Standalone bundles carry those locations with them. Each emitted line maps to one authored location, so Fino subexpressions sharing that emitted line share a trace location. [Fino mapper](crates/fino/examples/type-exports/rows.clj) · [Luau caller](crates/fino/examples/type-exports/runtime-error.luau)

When calling an exported `mlua::Function` directly from Rust, pass its error to `fino::remap_runtime_error(&lua, error)` with the same VM. The returned error retains its mlua variant and typed Rust callback causes.

## Edit and reload a live row

Start the script on a scratch copy so you can edit it while the prompt is open.

```sh
demo=$(mktemp -d)
cp -R crates/fino/examples/line-total/. "$demo/"
echo "$demo/main.clj"
target/debug/fino -i "$demo/main.clj" coffee
```

The script prints `coffee 18.00`. Its first return value becomes `workspace` in the same VM. Save the row, change its quantity, and call the exported function.

```text
fino=> (def row workspace)
{"label" "coffee", "price" 5, "quantity" 4, "total" 18}
fino=> (set! row.quantity 6)
nil
fino=> (rawequal row (refresh workspace))
true
fino=> row.total
27
```

In another window, open the printed path, change `(rows.discount 10)` to `(rows.discount 20)`, and save. Call the new version at the same prompt.

```text
fino=> (reload refresh)
"reloaded refresh"
fino=> (rawequal row (refresh workspace))
true
fino=> row.total
24
```

`refresh` resolves to the current `module.refresh`. A reference saved with `(def old-refresh refresh)` keeps the version it captured. `ctx` and `argv` are the values passed to the entry function. Ctrl-D exits the prompt.

Reload reads the Fino entry from disk, expands its macros again and replaces one exported function. The module must return a literal export map, optionally inside `let` or `do`. The replacement can capture local function definitions, scalar constants and imported modules. Runtime imports use the VM’s existing module cache. Fino reports an error for captures that would require recreating mutable state. If reading, compiling or constructing the replacement fails, the installed function stays callable. Use `fino check FILE` for static type diagnostics.

## Build a standalone executable

A prebuilt Fino runner can package a script for its own platform. Give the builder the entry file and its local modules. It expands Fino macros at build time, follows literal relative runtime imports, and stores the resulting Luau in a copy of the runner. The optional `--bytecode` flag compiles those modules to Luau bytecode before packaging. Both formats use the embedded VM.

From a release build, try line-total with the runner and inputs copied outside the checkout.

```sh
cargo build --release --locked
demo=$(mktemp -d)
cp target/release/fino "$demo/fino"
cp -R crates/fino/examples/line-total "$demo/source"
(
  cd "$demo"
  ./fino build source/main.clj -o line-total
  ./fino build --bytecode source/main.clj -o line-total-bytecode
  mkdir apps
  mv line-total line-total-bytecode apps/
  mv source source.saved
  cd apps
  ./line-total coffee
  ./line-total-bytecode coffee
)
```

Each executable prints `coffee 18.00`. The recipient needs only the executable for line-total. Scripts that invoke external programs still need those programs at runtime. The standalone app passes arguments such as `--help` and `task` to the script. A leading `-i` enters the live REPL after the script runs. Use a source-backed session to reload edits, then rebuild to distribute them.

### Look up a bundled function

Start either executable with `-i`. Both bundle formats carry the authored Fino definitions, so the prompt can show the typed parameter vector and the original macro call after the source tree is gone.

```text
$ ./line-total-bytecode -i coffee
coffee 18.00
fino=> (h refresh)
refresh [^rows.Row row]
main.clj:5:15
fino=> (s refresh)
main.clj:5:15
(fn [^rows.Row row]
                (->> row (rows.discount 10)))
```

`h` also shows a declared return hint and docstring when present. Both commands accept a name or dotted path such as `module.refresh`. They look up the live function, so `(def saved refresh)` keeps the source for that revision even after a source-backed reload. If the session or module defines `h` or `s`, that name calls the user-defined function. The VM keeps one source snapshot per distinct definition revision until the VM is dropped.

Use `fino check FILE` for static type diagnostics before building. Packaging itself runs in-process and needs neither Cargo nor the external analyzer.

### Inspect and complete a live row

Start either relocated executable with `-i coffee`. Inspection reads the fields on the row returned by `main`.

```text
fino=> (i workspace)
table
  label = "coffee"
  price = 5
  quantity = 4
  total = 18
fino=> (set! workspace.note "fresh")
nil
```

In the same terminal, type `workspace.` and press **Tab** once. The choices include `workspace.label`, `workspace.note`, `workspace.price`, `workspace.quantity` and `workspace.total`. Now type `no` and press **Tab** to complete `workspace.note`. Press **Enter** to read `"fresh"`. Assigning `nil` to the field removes it from the next completion. For a large table, type the first letters of the field name to narrow the choices. Inspection shows the stored fields, including nested tables and functions as type markers. Tab suggests string keys you can write as dotted Fino names.

## Embed in Rust

```sh
cargo run --locked --example embed
```

The example creates a table in its own Luau VM, loads the Fino module once with `fino::load_module(&lua, path)`, and saves its exported `refresh` function. The host changes the row quantity from 4 to 6 between calls. It prints `tea 18.00` and `tea 27.00`. Both calls return the original table. The host controls its VM’s native codegen and can opt into the same process provider as the CLI through `fino::standard_context`. [Rust example](crates/fino/examples/embed.rs)

On Apple Silicon, the discount helper was executing natively immediately before and after the arithmetic with codegen enabled. The interpreter produced the same total. A [regression test](crates/fino/tests/milestone.rs) repeats both runs in fresh VMs.

### Measure Fino-to-Luau emission

```sh
cargo run --release --locked --example bench_emit
```

The benchmark times warm, in-process calls to `fino::emit_file`, the API behind `fino emit`. Each call includes opening and reading the source, parsing, macro expansion, and generating Luau source. It reports microseconds per emission from nine batches of 256 calls after 16 warmups. Pass one or more file paths after `--` to measure your own inputs. [Benchmark](crates/fino/examples/bench_emit.rs)

The first release run on an Apple M4 Pro with macOS 27.2.1, Rust 1.100.1, and Luau 0.748 at compiler revision `f8acc3f` measured the following.

| Workload | Fino bytes | Luau bytes | Median µs | Batch range µs |
| --- | ---: | ---: | ---: | ---: |
| line-total `main.clj` | 739 | 803 | 449.42 | 430.72–519.25 |
| file-summary `main.clj` | 3,964 | 4,704 | 80.32 | 79.25–84.01 |

A repeat run measured 445.10 µs for line-total and 81.72 µs for file-summary. Line-total loads a macro module during emission.

### Measure native codegen throughput

The release benchmark uses the typed line-total pipeline and its strict Luau discount helper. Rust either calls the exported transform once per row or passes a batch to a Fino `doseq` loop that calls the same transform. Run on a host with Luau native codegen support. [Benchmark](crates/fino/examples/bench_line_total.rs) · [Fino batch loop](crates/fino/examples/line-total/batch.clj)

```sh
cargo run --release --locked --bin fino -- check crates/fino/examples/line-total/batch.clj
cargo run --release --locked --example bench_line_total
```

Each mode loads the same code in a fresh VM and reuses 4,096 Rust-created row tables with varied prices and quantities. Untimed VM interrupt probes report how the transform, helper, and loop are executing at those checkpoints. The harness removes the probe before 32 warmup passes per workload. Each timed sample transforms 2,097,152 rows. The harness balances measurement order across eight samples per combination, resets totals before each sample, and checks every row's final total afterward. It reports median throughput and the minimum and maximum sample rates.

One release run on an Apple M4 Pro with macOS 27.2.1, Rust 1.100.1, mlua 0.12.3, and Luau 0.748 produced these medians.

| Call path | Interpreter, M rows/s | Codegen on, M rows/s | Speedup |
| --- | ---: | ---: | ---: |
| Rust calls once per row | 17.37 | 23.60 | 1.36× |
| Fino loops over a batch | 17.01 | 21.83 | 1.28× |

A second run measured 1.39× and 1.29×, respectively. With codegen on, the probes observed native execution in the transform and discount helper on both paths. At the sampled checkpoints, the batch loop ran in the interpreter despite having native code available. Rust-per-row had higher throughput in both codegen-enabled runs on this workload. These figures measure execution over preallocated tables. VM startup, compilation, CSV parsing, and I/O have their own costs.

### Cancel a call and reuse the VM

```sh
cargo run --locked --example embed_interrupt
```

The host installs an `InterruptHandle` on its VM, invokes the saved Fino function inside `interrupt.run`, and supplies a context containing only `io["write-line"]`. The callback tells the host when the slow call starts so another Rust thread can call `request()`. The host receives an `Interrupted` error, then invokes the same function in the same VM with the same table and gets `count=42`. The example uses channels and does not install signal handlers. [Rust example](crates/fino/examples/embed_interrupt.rs) · [Fino script](crates/fino/examples/embed-interrupt.clj)

## Read lines from the standard library

Import `@fino/fs` from a Fino source file and call `(fs.read-lines ctx path)`. The function returns a dense Luau array of strings. It preserves blank lines and file bytes, treats LF and CRLF as line endings, and returns an empty array for an empty file. It reads the whole file through `ctx.fs.read`. The CLI supplies a disk provider. An embedder can construct a provider with `fino::filesystem` or supply its own table with the same shape. The `@fino/fs-types` import provides the Luau types used to check this contract. Both import names are reserved for Fino's shipped modules. [Fino implementation](crates/fino/stdlib/fs.clj) · [Luau types](crates/fino/stdlib/fs-types.luau) · [Rust example](crates/fino/examples/embed_read_lines.rs)

```sh
cargo build --locked
script=crates/fino/examples/read-lines/main.clj
notes=$(mktemp)
printf 'alpha\r\n\nbeta\n' > "$notes"
target/debug/fino check "$script"
target/debug/fino "$script" "$notes"
cargo run --locked --example embed_read_lines
```

Both runs print `alpha||beta`. The Rust example serves the bytes from memory. The checker follows the imports and checks the call without reading the input file. The provider accepts UTF-8 paths and reports read failures with the path.

Build a standalone executable with `fino build "$script" -o read-lines` or add `--bytecode`. The runner ships the standard-library sources and includes the example's imported modules in either bundle format. The relocated executable needs the input file at runtime. Start it with `-i "$notes"` and use `(s read-lines)` to see the shipped Fino definition.

## Summarize a directory

The file-summary task imports `@fino/fs` to list entries and `@fino/path` to join a directory with each filename. It reports bytes, LF-delimited lines, and ASCII-whitespace-separated words. Directory mode takes one directory and summarizes its immediate regular files in filename order. It skips entries listed as subdirectories or symlinks. It opens the selected paths after listing them. For explicit files in argument order, use the named `report` task. [Fino script](crates/fino/examples/file-summary/main.clj)

```sh
cargo build --locked
data=$(mktemp -d)
printf 'one two\n' > "$data/notes.txt"
printf 'three' > "$data/more.txt"
script=crates/fino/examples/file-summary/main.clj
target/debug/fino check "$script"
target/debug/fino "$script" "$data"
cargo run --quiet --locked --example embed_file_summary -- "$data"
target/debug/fino task "$script" report "$data/notes.txt"
```

Both directory runs print the same rows and `TOTAL: 13 bytes, 2 lines, 3 words`. The Rust host supplies `ctx.fs`, `ctx.path`, and a checked `ctx.io.write-line` callback. `fs.list` returns a sorted array of tables with `name` and `kind` fields. `path.join` follows the host OS's path rules, including replacing the base when the second path is absolute. Paths and directory entry names must be UTF-8. [Rust host](crates/fino/examples/embed_file_summary.rs)

Start with `-i` to inspect the returned report. After editing a row, call `(workspace.refresh)` to recompute totals from the same in-memory rows. `(workspace.format)` returns the current text report.

### Summarize files recursively

`fs.glob(ctx, directory, pattern)` returns matching regular file paths in lexical order. Match against paths relative to `directory` using `/` between components. `*`, `?`, and character classes match within a component. A whole `**` component spans any number of directories. Matching is case-sensitive and includes dotfiles. The disk provider skips non-UTF-8 names and entries reported as symlinks below the starting directory. It returns paths joined to the supplied directory in the host OS's format. An unmatched pattern produces an empty array. [Filesystem types](crates/fino/stdlib/fs-types.luau)

```sh
cargo build --locked
data=$(mktemp -d)
mkdir -p "$data/notes/drafts"
printf 'one two\n' > "$data/notes.txt"
printf 'three' > "$data/notes/drafts/more.txt"
printf 'ignored' > "$data/notes/drafts/skip.csv"
target/debug/fino task crates/fino/examples/file-summary/main.clj glob "$data" '**/*.txt'
target/debug/fino crates/fino/examples/file-summary/report.luau "$data" '**/*.txt'
```

Both entries use the same report code and print the same two file rows and `TOTAL: 13 bytes, 2 lines, 3 words`. A Rust host can run either entry with `fino::disk_filesystem` or supply a `ctx.fs.glob` provider that returns file paths. [Lisp task](crates/fino/examples/file-summary/main.clj) · [Luau script](crates/fino/examples/file-summary/report.luau) · [CLI and embedding tests](crates/fino/tests/file_summary.rs)

### Reload a workspace method

In the file-summary REPL, save the current method with `(def saved workspace.describe)`. Edit the format string in `describe-row` on disk, then enter `(reload workspace.describe)`. Call `(saved)` and `(workspace.describe)` to compare both formats over the current workspace.

The entry declares reloadable methods in its literal `:workspace-methods` export map. Each value is a factory that takes the live workspace table and directly returns a function literal. Reload rebuilds the selected factory and its lexical helpers, then binds the method to that table. Put computation and mutations inside the returned function, where they run when you call the method. If compilation or construction fails, the REPL keeps the installed method. Other methods and saved references continue using their original closures. [File-summary source](crates/fino/examples/file-summary/main.clj) · [Reload test](crates/fino/tests/repl.rs)

## Read environment values and write output

`@fino/env` looks up a variable through `ctx.env`. An absent variable returns `nil` and a defined empty variable returns `""`. Names must be UTF-8. On Unix, values preserve the original bytes. On Windows, values use Rust’s OS-string encoding, and a console stream requires valid UTF-8.

```clojure
(let [env (require "@fino/env")
      io (require "@fino/io")]
  {:main (fn [ctx _argv]
           (io.write-line ctx (or (env.get ctx "FINO_GREETING") "hello")))})
```

`io.write-line` and `io.write-error-line` write to stdout and stderr respectively and append a newline. `io.write` writes exactly the supplied bytes to stdout. The CLI provider flushes the stream and reports failures to the script. Embedders can supply matching tables or opt in to `fino::environment` and `fino::standard_io`. The contracts live in `@fino/env-types` and `@fino/io-types`. [Provider contract](crates/fino/stdlib/io-types.luau) · [Embedded checks](crates/fino/tests/environment_io.rs)

### Read standard input

`io.read-line` returns the next input line as bytes in a Luau string. It removes LF or CRLF, preserves an empty line as `""`, and returns `nil` at EOF. The last line can end without a newline.

```clojure
(let [io (require "@fino/io")]
  {:main (fn [ctx _argv]
           (let [line (io.read-line ctx)]
             (when line (io.write-line ctx line))))})
```

A piped REPL and its scripts take turns reading the same stream. In a terminal, the script reads from stdin during evaluation, and the editor handles commands when control returns to the prompt. On Unix, Ctrl-C interrupts a waiting read and leaves a live REPL usable. On Unix, a script read from a terminal reopens the stdin device for interruptible reads, so the device must be accessible to the runner. An embedded host supplies `ctx.io["read-line"]` to choose the input source. [Input contract](crates/fino/stdlib/io-types.luau) · [CLI and embedding tests](crates/fino/tests/input.rs)

## Transform dense arrays

`@fino/array` provides `(array.map f values)` and `(array.filter pred values)` for dense, 1-based Luau arrays. Both visit elements in order and return fresh outer tables. A filtered row is the original Luau table. Mapping can return the same row or a different value. Each map call uses the callback's first result and raises an error if that result is `nil`. Filtering retains an element when the predicate's first result is truthy. [Fino implementations](crates/fino/stdlib/array.clj)

```clojure
(let [array (require "@fino/array")]
  {:main (fn []
           (let [even? (fn [^number n] (= (% n 2) 0))
                 times-ten (fn [^number n] (* n 10))
                 evens (array.filter even? [1 2 3 4])]
             (print (table.concat (array.map times-ten evens) ", "))))})
```

This prints `20, 40`. The checker infers the callback's element type and the result's element type. [Checker and Rust embedding tests](crates/fino/tests/array.rs)

### Group and sort rows

`(array.group-by key-fn values)` returns a new table of dense arrays. Each group keeps its rows in input order. The key function's first result must be a valid Luau table key. `(array.sort before? values)` returns a shallow sorted copy. The comparator returns true when its first argument belongs before its second. Equal elements have unspecified order, as in Luau's `table.sort`. Both helpers retain the original row values.

```clojure
(let [array (require "@fino/array")]
  {:main (fn []
           (let [rows [{:kind "tea" :price 7} {:kind "coffee" :price 4} {:kind "tea" :price 2}]
                 kind (fn [^{:kind string :price number} row] row.kind)
                 before? (fn [^{:kind string :price number} a ^{:kind string :price number} b]
                           (< a.price b.price))
                 grouped (array.group-by kind rows)
                 sorted (array.sort before? grouped.tea)]
             (print (:price (get sorted 1)))))})
```

This prints `2`. The checker infers the key and row types for grouping. Sorting uses an explicit Luau generic to connect the comparator's argument types with the array's element type. [Grouping source](crates/fino/stdlib/array.clj) · [Sorting source](crates/fino/stdlib/array-sort.luau)

## Encode and decode JSON

`@fino/json` works in the CLI, in an embedded Fino module, and in standalone executables. An empty table encodes as `{}`. Use `(json.array)` to create an empty array or `(json.array values)` to make a shallow array copy. Decoded arrays retain their array shape when emptied. `json.null` preserves null fields and array positions. Luau `nil` means absence.

```clojure
(let [json (require "@fino/json")]
  {:main (fn []
           (print (json.encode (json.array)))
           (print (json.encode (json.decode "{}")))
           (print (json.encode (json.decode "[null,{},[],false]"))))})
```

The three lines are `[]`, `{}`, and `[null,{},[],false]`. Objects use UTF-8 string keys and arrays use dense indices starting at 1. The encoder rejects cycles, holes, mixed table keys, invalid UTF-8, and unsupported values. Numbers must be finite. Integral values must be within ±9,007,199,254,740,991. Fractional numbers use ordinary floating-point precision.

Each operation handles one complete document, up to 16 MiB and 127 nested containers. The checker treats decoded data as `unknown`. Syntax and data errors raise runtime errors. Duplicate object keys use the last value when decoding, and encoded object key order is unspecified. [JSON tests](crates/fino/tests/json.rs)

## Encode and decode CSV

`@fino/csv` exposes `encode(rows)` and `decode(text)` in Luau and Fino Lisp. Rows and fields use dense, 1-based arrays, and each field is a Luau byte string. Supply a header as the first row when you need one. Decoding returns it alongside the other rows. Convert numbers to strings when building a report. [Typed module](crates/fino/stdlib/csv.luau)

The writer quotes every field, doubles embedded quotes, and ends records with CRLF. An empty document encodes as an empty string. Each encoded row must contain at least one field, and rows can have different widths. The reader accepts LF and CRLF and skips blank lines outside quoted fields. [Codec tests](crates/fino/tests/csv.rs)

### Write file-summary as CSV

```sh
cargo build --locked
data=$(mktemp -d)
mkdir "$data/notes"
printf 'one two\n' > "$data/first, draft.txt"
printf 'three' > "$data/notes/more.txt"
target/debug/fino task crates/fino/examples/file-summary/main.clj csv "$data" '**/*.txt' > "$data/lisp.csv"
target/debug/fino crates/fino/examples/file-summary/report.luau --csv "$data" '**/*.txt' > "$data/luau.csv"
cmp "$data/lisp.csv" "$data/luau.csv"
```

Both entries write `file, bytes, lines, words` columns, the sorted file rows, and a final `TOTAL` row. They use `io.write` to send the complete CSV document to stdout. A Rust host can supply a `ctx.io.write` callback to capture the same bytes. [Lisp task](crates/fino/examples/file-summary/main.clj) · [Luau script](crates/fino/examples/file-summary/report.luau) · [CLI and embedding tests](crates/fino/tests/file_summary.rs)

## Compose named tasks

The toolkit task file publishes three named tasks. `files` lists the immediate regular files in one directory. `stats` summarizes explicit file paths in argument order. `report` passes the list of paths from `files` to `stats`. A standalone build runs the same composed report as its default entry. [Task file](crates/fino/examples/toolkit-tasks.clj)

```sh
cargo build --locked
data=$(mktemp -d)
printf 'one two\n' > "$data/notes.txt"
printf 'three' > "$data/more.txt"
script=crates/fino/examples/toolkit-tasks.clj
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

The example's `report` task runs the Luau check, the Lisp line count, and then its own Lisp function. The count also depends on the check, so the run exercises a shared dependency. The final line is `--help|--|two words`. [Luau script](crates/fino/examples/project-tasks/verify.luau) · [Lisp tasks](crates/fino/examples/project-tasks/report.clj)

```toml
version = 1

[tasks.report]
description = "Run the Luau check and Lisp count, then report."
file = "report.clj"
task = "finish"
depends = ["check", "count"]
```

`file` is relative to the manifest and can point to a top-level Luau script or a module. A module runs its `main` by default. Set `task` to select an export from its `tasks` table. A task with dependencies can omit `file` to act as a group.

Fino resolves the selected dependency graph before running any code. It reports missing dependencies and cycles, runs dependencies in the order they are declared, and runs each task once per invocation. Tasks share one VM and host context, start from the manifest directory, and stop at the first raised error. Only the selected task gets the literal command-line arguments. Dependencies get an empty array, and groups take no arguments. [Integration tests](crates/fino/tests/project_tasks.rs)

```sh
"$runner" tasks watch report --help -- "two words"
```

`fino tasks watch` validates the manifest and task graph, then runs the task immediately. It watches the selected manifest and source files with extensions `.luau`, `.lua`, `.fino`, and `.clj` under the project directory. Save a source file such as `verify.luau` to run the graph again. Edits during a run are coalesced, and each run rereads the manifest and starts a fresh VM so imports reflect the current files. Once watching starts, an invalid manifest or a task failure prints a diagnostic and waits for the next edit. On Unix, press Ctrl-C to stop watching and cancel an active run.

Keep generated source files outside the project directory to prevent builds from triggering themselves. After moving a directory, save a source file or the manifest to trigger a rebuild if the watcher reports only the directory change.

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

`equal(actual, expected)` uses Luau equality. `throws` checks that the callback raises and can match literal text in the error. Use `--filter TEXT` to select tests by a case-sensitive substring of `file::name`. The runner executes the top level of each discovered suite to find its cases and reports any suite load errors, even when the filter would skip all of its cases. Results are ordered by file and case name.

`--json` writes a report to stdout on completion, with `passed`, `failed`, `tests`, and `suite_errors`. Each case has a `file`, `name`, and `status`, with an `error` on failure. Test logs from `print` and the standard I/O provider go to stderr. On Unix, stderr also receives native output and inherited subprocess logs. The exit status is `0` when all selected tests pass, `1` for a test or suite failure, and `2` when nothing matches or the command arguments or scan fail. On Unix, Ctrl-C exits with `130`.

Try the line-count reference project with an installed `fino` on PATH. It checks the input in a dependency task and prints the count from a shared Luau module.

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

## Report Git status from the CLI and Rust

The Lisp and strict Luau Git status examples use the same `@fino/process` API, parser, and formatter. The Lisp entry uses `->>` to compose the parser and directory grouping. Both workspaces hold raw paths, and the printed report percent-escapes bytes such as spaces, newlines, and literal `%` characters so each row occupies one line. [Lisp entry](crates/fino/examples/git-status/main.clj) · [Luau entry](crates/fino/examples/git-status/report.luau) · [Git porcelain v2 format](https://git-scm.com/docs/git-status#_porcelain_format_version_2)

On Unix with Git on `PATH`, pass a repository directory to the default entry or the `status` task. With no directory argument, the report uses the current working directory.

```sh
cargo build --locked
script=crates/fino/examples/git-status/main.clj
target/debug/fino check "$script"
target/debug/fino task "$script" status .
target/debug/fino -i "$script" .
```

Run the same commands with `crates/fino/examples/git-status/report.luau` to use the Luau entry.

`run(ctx, argv, options)` from `@fino/process` delegates to the process provider in `ctx`. Its options include working directory, environment overrides, byte input, stream modes, a capture limit, and a deadline. Captured output is a byte string. An inherited stream has no output field in the result. A nonzero child exit is a result with an exit status. Failures such as inability to start the child raise an error. The standard process provider runs on Unix. [Process module and types](crates/fino/stdlib/process.luau)

In the REPL, `(workspace.format)` formats the current rows. `(workspace.refresh)` reruns Git and updates the same workspace table after the command and parser succeed. A Rust host can load the same entry into its own VM and supply `ctx.process.run` and `ctx.io["write-line"]`. The integration tests exercise the standard process provider and a replay of its recorded response. [CLI and embedding tests](crates/fino/tests/git_status.rs)

If Git is still running when you press **Ctrl-C**, the REPL cancels the command and returns to the prompt. You can format the previous report or call `(workspace.refresh)` again. The interrupted refresh test checks that Git has exited, the previous groups and user-added fields survive, and a later refresh picks up a new file. [REPL integration test](crates/fino/tests/git_status.rs)

## Stream a command with a deadline

Set `stdout` or `stderr` to `"inherit"` to send that stream directly to the host's OS descriptor as the child writes. Each stream defaults to `"capture"`. The example runs the same shell command first from Luau and then from Fino Lisp. Both inherit stdout and stderr and use the same `timeout-ms` option. [Luau script](crates/fino/examples/process-deadline/stream.luau) · [Lisp task](crates/fino/examples/process-deadline/stream.clj)

```sh
cargo build --locked
runner="$PWD/target/debug/fino"
cd crates/fino/examples/process-deadline
"$runner" tasks run stream
FINO_DEMO_TIMEOUT_MS=200 "$runner" tasks run stream
```

In the first run, each child prints its start lines, waits a second, and prints its finish line before the next task. In the second, the first child's start lines still arrive live. The deadline stops that task and the command exits with status 1 before the Lisp and final tasks run.

`timeout-ms` is an optional positive integer in milliseconds. The monotonic clock starts after spawn and includes capture draining. Fino checks for completion when each poll wakes before testing the deadline. On expiry, Fino kills the still-owned process group and reaps the direct child before raising a `ProcessError` with kind `"timeout"`. If the direct child was already reaped, Fino closes any remaining capture pipes. A Rust embedder can read the partial captured bytes with `ProcessError::partial_output()`. The wall time includes spawn and OS cleanup. [Live streaming and cleanup tests](crates/fino/tests/unix_process.rs)

## Discover and call MCP tools over stdio

Build with the optional `mcp` Cargo feature, then pass `--mcp` before the script or `check` subcommand to enable the `@fino/mcp` import. Both languages use the same typed Luau module. The file-summary example starts a Unix stdio server, discovers `file_summary` and its schemas, and calls it with a filename.

```sh
cargo build --locked --features mcp
runner="$PWD/target/debug/fino"
example="$PWD/crates/fino/examples/mcp-file-summary"
fixture=$(mktemp -d)
printf 'one two\n\nlast word' > "$fixture/notes.txt"

"$runner" --mcp check "$example/client.clj"
"$runner" --mcp check "$example/client.luau"
"$runner" --mcp "$example/client.clj" "$runner" "$fixture" "$example/tool.luau" notes.txt
"$runner" --mcp "$example/client.luau" "$runner" "$fixture" "$example/tool.luau" notes.txt
```

Both clients print the discovered definition and a result with `structuredContent` equal to `{"file":"notes.txt","bytes":18,"lines":3,"words":4}`. The stdio launcher can also be used directly as `fino --mcp mcp serve --root DIRECTORY TOOL`. It loads one local module exporting `tool` (name, description, input schema, and output schema) and `run(args, ctx)`. The example's filesystem provider reads one regular file by basename from the configured root, with a 1 MiB limit and symlink traversal disabled. The launcher gives each tool invocation a five-second Luau execution deadline and sends script output and handler diagnostics to stderr. [Fino Lisp client](crates/fino/examples/mcp-file-summary/client.clj) · [Luau client](crates/fino/examples/mcp-file-summary/client.luau) · [Tool](crates/fino/examples/mcp-file-summary/tool.luau)

Use `mcp.with_stdio(ctx, {command = executable, args = argv}, callback)` in Luau or its equivalent in Fino Lisp. The callback gets `list_tools()` and `call_tool(name, arguments)`. The server validates inputs and structured results against the tool's schemas. A tool failure is returned in the result's `isError` field. Provider and protocol failures raise a script error. After catching one with `pcall`, `mcp.failure(ctx, err)` returns a kind, message, and the JSON-RPC error code when available. A Rust host can downcast to `fino::mcp::McpError`.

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

"$runner" --mcp check "$example/typed-client.clj"
"$runner" --mcp check "$example/typed-client.luau"
"$runner" --mcp "$example/typed-client.clj" "$runner" "$fixture" "$example/tool.luau" notes.txt
"$runner" --mcp "$example/typed-client.luau" "$runner" "$fixture" "$example/tool.luau" notes.txt
```

Both callers get `Args` with a required string `file` and `Output` with numeric `bytes`, `lines`, and `words`. Change the filename argument in either caller to `42` and `fino check` flags the number in the original source. The wrapper raises tool errors and checks the types of fields in the response before returning it. [Generator](crates/fino/examples/mcp-file-summary/generate-wrapper.luau) · [Generated wrapper](crates/fino/examples/mcp-file-summary/file-summary-tool.luau) · [Fino Lisp caller](crates/fino/examples/mcp-file-summary/typed-client.clj) · [Luau caller](crates/fino/examples/mcp-file-summary/typed-client.luau)

The generator supports closed object inputs with required or optional scalar fields, optional nullable scalars, and arrays of scalars or string enums. Omitted fields stay absent, and empty arrays are sent as `[]`. Published output schemas support closed records with scalar, array, and nested object fields. Integer fields use Luau `number`. The wrapper checks that integer results are whole numbers, and the server validates schema refinements such as `minLength` and `minimum`.

### Publish a local tool artifact

`mcp publish` checks the tool and packages its literal runtime imports into a source-only artifact. `mcp inspect` reads the tool name, schemas, module inventory, declared capabilities, and source checksum directly from the manifest. Publication requires a new output path and a repeatable tool definition.

```sh
"$runner" --mcp mcp publish --fs-read "$example/batch-tool.luau" -o batch.finomcp
"$runner" --mcp mcp inspect batch.finomcp
"$runner" --mcp mcp serve --root "$fixture" --artifact batch.finomcp
```

Copy the artifact to another workspace and use it with an MCP-enabled Fino runner over stdio or loopback HTTP. The filesystem root is granted at serve time, so each workspace can supply its own input directory. A package declaring `read_file` through `--fs-read` requires `--root`. The grant allows reads of regular files by basename, with the same limits as source tools. The SHA-256 identifies the packaged source bytes. [Relocation and grant tests](crates/fino/tests/mcp_publish.rs)

### List Due sessions over MCP

The same generator works against Due 0.2.1. Give it the installed `due` executable and `mcp --cwd DIRECTORY` as the stdio server command.

```sh
due_bin=$(command -v due)
due_example="$PWD/crates/fino/examples/mcp-due"
directory="$PWD"
generated=$(mktemp)
"$runner" --mcp "$example/generate-wrapper.luau" session_list \
    "$due_bin" mcp --cwd "$directory" > "$generated" &&
    mv "$generated" "$due_example/session-list.luau"

"$runner" --mcp check "$due_example/list.clj"
"$runner" --mcp check "$due_example/list.luau"
"$runner" --mcp "$due_example/list.clj" "$due_bin" "$directory"
"$runner" --mcp "$due_example/list.luau" "$due_bin" "$directory"
```

Set `directory` to the workspace whose sessions you want to list. Both examples request up to three recent non-pilot sessions in that directory and show the session ID, provider, and state. The generated `state` filter accepts an array drawn from Due's seven state names. Due publishes the input schema and returns a structured object with no advertised output schema; each field starts as `unknown`. Both examples share a Luau module that validates and projects the fields they display. [Generated Due wrapper](crates/fino/examples/mcp-due/session-list.luau) · [Fino Lisp caller](crates/fino/examples/mcp-due/list.clj) · [Luau caller](crates/fino/examples/mcp-due/list.luau)

## Development

```sh
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
```

On Unix, the relocated-terminal tests use Python 3 to drive a pseudoterminal.

The active workspace member is `crates/fino`. The previous Fennel prototype and its historical guides are available at the [pinned revision](https://github.com/joshrotenberg/fino/tree/f2be523b0f0f0a03a2bf72409d6c0ccf620d4c37).
