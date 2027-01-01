# Write a script in Taro

[Taro](https://github.com/fino-run/taro) is a small Lisp that compiles to typed Luau. fino contains its compiler, so `fino` runs, checks, tests and builds a `.taro` file as it does a `.luau` file. The [Taro reference](https://github.com/fino-run/taro/blob/v0.3.0/docs/reference.md) describes the language. This page covers what is different on fino.

## Run a file

<!-- sample: file=sizes.taro -->

```clojure
(local (ctx argv) ...)

(fn describe [directory: string] -> string
  (local entries (fs.list ctx directory))
  (string.format "%s has %d entries" directory (# entries)))

(print (describe (or (. argv 1) ".")))
```

```sh
mkdir notes
touch notes/a.txt notes/b.txt
fino sizes.taro notes
```

<!-- sample: output -->

```text
notes has 2 entries
```

- The file reads the [context and the arguments](scripts.md) from `...`, like a Luau script.
- `fs` needs no `require`. A name such as `fs`, `json` or `process` that the file does not bind is the `@fino` module of that name. This holds for every module in the [reference](../reference/README.md) whose name has no hyphen. A name that the file binds hides the module. A name that only a type uses, as in `process.Context`, needs `(local process (require :@fino/process))`.
- The functions are those of the reference, with `ctx` as their first argument.
- The value of the last form is ignored, unless it is a table with a `main` function. Then fino calls `main` with the context and the arguments.

`fino check` reads `...` as `any`. To have the checker look at the use of `ctx` and `argv`, write `(local (ctx argv) (host.arguments ...))`.

## Start programs

<!-- sample: file=branch.taro -->

```clojure
(local ctx ...)
(local script (require :@taro/script))
(local {: sh : sh!} (script.commands ctx))

(local words (sh "printf" "%s\n" "one two"))
(sh! "echo" "captured:" words)
(print (pcall sh "/bin/sh" "-c" "exit 3"))
```

```sh
fino branch.taro
```

<!-- sample: output -->

```text
captured: one two
false	/bin/sh -c "exit 3" exited with code 3
```

`sh` gives the output of a program without the last line break. `sh!` shows the output in the terminal. Both raise an error when the program fails. A table after the arguments can have `:cwd`, `:env`, `:stdin`, `:timeout` in seconds, and `:max_output`. `sh` takes up to 1 MiB of output unless `:max_output` is set, in bytes, and raises an error for more.

`script.commands` takes `ctx`, because a module can start programs only after it is given the context. Call it once and pass `sh` on, or pass `ctx`. In a [task scope](concurrency.md), `sh` lets other tasks run while it waits, and cancelling the scope stops the program. This is where `@taro/script` differs from Taro's own, whose `sh` needs no context. It also has no `script-args` and no `parse-args`. The arguments are in `argv`, and [`cli`](arguments.md#parse-options) reads options from them.

## Use modules

A Taro file can `require` Taro and Luau modules, and a Luau file can `require` a Taro module. Types that a module exports with `export-type` cross over.

<!-- sample: file=area.taro -->

```clojure
(export-type Shape {:w number :h number})

(fn area [{: w : h}: Shape] -> number
  (* w h))

{: area}
```

<!-- sample: file=total.luau -->

```luau
--!strict
local shapes = require("./area")
local square: shapes.Shape = {w = 3, h = 3}
print(shapes.area(square))
```

```sh
fino check total.luau
fino total.luau
```

<!-- sample: output -->

```text
9
```

When `area.taro` and `area.luau` are both there, `./area` is the Taro file, because the `taro` command writes its output to `area.luau`. Write `./area.luau` for the other. With `area.lua` in place of `area.luau`, `./area` is an error, as it is for `area.lua` and `area.luau`.

| Library | On fino |
| --- | --- |
| `@taro/core`, `@taro/schema`, `@taro/task`, `@taro/test` | Taro's own |
| `@taro/script` | fino's version, as above |
| `@taro/api`, `@taro/mcp` | Not available, because they use libraries of Lune that fino does not have |
| `@lune/fs`, `@lune/process` | The [parts that fino has](../runtime-compatibility.md) |

## Read errors

Messages name the line of the Taro file. That holds for run-time errors, tracebacks, caught errors, breakpoints in [`fino debug`](../debugger-workflow.md) and [executables](build.md). A compile error and a problem that `fino check` finds have a column too.

<!-- sample: file=price.taro -->

```clojure
(fn total [price: number count: number] -> number
  (* price count))

(print (total 3 "two"))
```

<!-- sample: fails=1 -->

```sh
fino check price.taro
```

<!-- sample: stderr -->

```text
price.taro:4:17: TypeError: Expected this to be 'number', but got 'string'
(print (total 3 "two"))
                ^
```

## Test

`fino test` finds `*.test.taro`, and the names that the `taro` command uses, `*_test.taro` and `*-test.taro`. A file defines its cases with `deftest`, or returns a table of functions that take `ctx`, as a [Luau suite](testing.md) does. It can do both, and then every function in the table is a case too. Without file names, `fino test` skips a `.test.luau` file beside a `.test.taro` file of the same name, because the `taro` command writes its output there.

<!-- sample: file=area_test.taro -->

```clojure
(import-macros {: deftest : assert-eq} :@taro/test)
(local shapes (require :./area))

(deftest multiplies
  (assert-eq 6 (shapes.area {:w 2 :h 3})))
```

```sh
fino test area_test.taro
```

<!-- sample: output -->

```text
PASS area_test.taro::multiplies
1 passed, 0 failed, 0 suite errors
```

## Limits

- The prompt, `fino -e` and `fino repl` take Luau. `fino -i FILE` runs a Taro file and then opens the Luau prompt.
- `fino` does not format Taro and has no `taro` commands such as `new` and `add`.
- An executable holds the generated Luau and no Taro source, so `:source` in its prompt cannot show a function of a Taro file.
- Macros run while a file compiles, apart from the script. They cannot read files, use the context or change Luau's libraries. Their `print` writes to standard error.
