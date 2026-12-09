# Writing Fino Lisp

Fino Lisp has a [dedicated language and compiler epic](https://github.com/joshrotenberg/fino/issues/16). It targets the same Luau runtime and standard library used by plain Luau scripts. [Runtime roadmap](runtime-plan.md)

Fino Lisp expressions use Lisp syntax and produce Luau values. The example below reads two rows, calculates the first row's total, and uses a string search to show how several return values travel through a program. Run it from the repository root. [Complete example](../crates/fino/examples/language/main.clj)

```sh
cargo build --locked
script=crates/fino/examples/language/main.clj
target/debug/fino check "$script"
target/debug/fino "$script"
target/debug/fino emit "$script"
```

Running the script produces three lines.

```text
tea total 20
match 7..9
packed nils 2
```

## Tables, bindings and mutation

A map literal like `{:price 5 :quantity 4}` creates a Luau table with string keys. An array literal like `[row]` creates a Luau table whose first element is at index 1. A `let` evaluates its bindings in order, so later bindings can use earlier ones.

```clojure
(let [row {:price 5 :quantity 4}
      rows [row]
      {:keys [price quantity]} (get rows 1)]
  (* price quantity))
```

This returns `20`. The `{:keys [...]}` pattern evaluates its initializer once, takes the first value it returns and reads the named fields from that table. In the full example the initializer increments a counter and returns two rows. The counter ends at 1 and both fields come from the first row.

Fields are read in the order listed in `:keys`, using ordinary Luau indexing with the exact string spelling of each name. The conformance fixture compares the bindings to direct Luau field access, including a hyphenated key, a `false` value, and an absent field that reads as `nil`. [Destructuring fixture](../crates/fino/tests/conformance/let-destructuring.clj)

`(rawequal row (get rows 1))` tests table identity. A write through either reference is visible through the other. `(set! row.note nil)` removes the `"note"` key. For a row with a declared Luau type, the field must admit `nil` for that write to pass the checker.

## One value or several

In a call, the function comes first. Here `string.find` returns the first and last positions of the matched text. The final expression of `positions` is a direct call, so the function returns both `7` and `9`.

```clojure
(defn positions []
  (string.find "green tea" "tea"))
```

| Where the call appears | Fino expression | Result |
| --- | --- | --- |
| Single-name binding | `(let [start (positions)] start)` | `7` |
| Record field | `{:start (positions)}` | The `"start"` field is `7` |
| Final argument | `(table.pack 0 (positions))` | Values `0, 7, 9` with `.n` equal to 3 |
| Earlier argument | `(table.pack (positions) 0)` | Values `7, 0` with `.n` equal to 2 |
| Final array element | `[0 (positions)]` | A table with `0, 7, 9` at indices 1 through 3 |
| Earlier array element | `[(positions) 0]` | A table with `7, 0` at indices 1 and 2 |

Use `table.pack` when the number of results matters. `(table.pack nil nil)` records `.n` as 2 even though looking up either slot yields `nil`. Use `(unpack packed 1 packed.n)` to forward the full count, including trailing nils.

The conformance fixture checks both single-value and expanding positions, including an interior `nil` and a trailing `nil` in the same result pack. [Multiple-returns fixture](../crates/fino/tests/conformance/multiple-returns.clj)

## Control flow

Fino follows Luau truthiness. Only `false` and `nil` fail a condition. Zero is true.

- `(if test yes no)` evaluates one branch. It produces one value in an argument or other expression position. In the final position of a function body, the selected branch can return multiple values.
- `(when test body ...)` evaluates the body in order when the test is true. A skipped or empty body produces one `nil` when a result is needed.
- `(cond test expression ...)` checks its pairs in order and evaluates the expression for the first true test. An optional `:else` can appear as the last test. If no test matches and there is no fallback, the result is one `nil`.
- `do` evaluates its forms in order and returns the final form's results. `while` repeats while its test is true. `doseq` iterates an array using `ipairs`, and `each-kv` visits table entries using `next`.

The fixture checks branch order, skipped bodies, fallbacks, the two positions of `if`, and the three loop forms. [Control-flow fixture](../crates/fino/tests/conformance/control-flow.clj)

The current checker rejects `(table.pack (when true (pair)))` when `pair` returns two numbers, for example from `(unpack [7 9] 1 2)`. At runtime the taken path produces two results and the skipped path produces one `nil`.

## Macros and typed functions

The line-total script imports the `->>` macro from another Fino file and `rows.discount` from strict Luau. This excerpt defines a function whose parameter uses the Luau module's exported `Row` type. [Line-total script](../crates/fino/examples/line-total/main.clj)

```clojure
(fn [^rows.Row row]
  (->> row (rows.discount 10)))
```

The pipeline expands to `(rows.discount 10 row)`. Each stage receives the previous form as its final argument. Evaluation follows the resulting nested call, so a stage's explicit argument can run before the input expression. Bind the input in a `let` first when it needs to run first. You can see the expanded call with `target/debug/fino emit crates/fino/examples/line-total/main.clj`. [Macro definition](../crates/fino/examples/line-total/flow.clj)

A bare function name is a call with the accumulated expression as its sole argument. With zero stages, the expansion is the input expression. The conformance fixture compares a multistage pipeline with its handwritten expansion. Both produce the same result and trace, including the outer call's explicit arguments running before the input. [Thread-last fixture](../crates/fino/tests/conformance/thread-last.clj)

### Author macros

Put `(require-macros "./module" [name ...])` before the module's other forms. The imported module exports transformer functions. During compilation, a list whose head names an imported transformer is replaced by the transformer's result. Expansion continues through the replacement. The macro import itself adds no runtime imports.

A transformer receives the syntax API and the caller's form. A form's `.token` is its raw token, and `.items` gives an editable array of child syntax. `syntax.list`, `syntax.vector`, and `syntax.symbol` create syntax anchored to an existing form. Reusing an authored child keeps its original source span. Use `syntax.gensym` for a temporary binding and reuse the returned symbol for each reference to that binding. The generated name avoids identifiers already present in the expanded program.

The fixture imports a helper relative to the macro module, checks nested expansion, and verifies that a temporary preserves caller bindings and evaluates each input once. Separate diagnostics check the original argument and both sides of an expansion error. [Macro fixture](../crates/fino/tests/conformance/macro-expansion.clj) · [Argument error](../crates/fino/tests/conformance/macro-expansion-bad-argument.clj#L3) · [Arity error](../crates/fino/tests/conformance/macro-expansion-bad-arity.clj#L3)

### Bundled conditional transformers

`when` and `cond` share one embedded bytecode module. The Rust compiler loads it on the first use of either form on a compiler thread. The transformers return positions in the original call, which lets Rust emit the original child forms with their source spans. `cond` reads test tokens through a callback scoped to expansion.

Cargo compiles the checked-in Luau snapshot with the pinned Luau compiler. The snapshot test verifies that Fino emits it byte for byte. After editing the Fino transformer source, regenerate the snapshot using a built runner. [Fino transformers](../crates/fino/src/compiler/conditionals.clj) · [Luau snapshot](../crates/fino/src/compiler/conditionals.luau)

```sh
target/debug/fino emit crates/fino/src/compiler/conditionals.clj > crates/fino/src/compiler/conditionals.luau
cargo test --locked -p fino --lib embedded_conditionals_snapshot_matches_fino_source
```

## Export types to Luau

A module returns the value of its final expression. Return a table to expose named values or a `:main` function to run the module directly. Top-level `defn` forms create local functions that the module can put in its returned table.

Declare a type alias at module scope before the final expression. This module uses `^Row` for a single row and `^[Row]` for a Luau array of rows. [Fino module](../crates/fino/examples/type-exports/rows.clj)

```clojure
(export-type Row {:price number :quantity number})

(let [array (require "@fino/array")]
  {:totals (fn [^[Row] rows]
             (array.map (fn [^Row row] (* row.price row.quantity)) rows))})
```

Fino emits a Luau `export type Row` declaration. A strict Luau caller imports the module as `report` and uses `report.Row` for the input table. Luau infers numeric elements for the result of `report.totals` from the map callback. [Luau caller](../crates/fino/examples/type-exports/caller.luau) · [Luau type syntax](https://luau.org/syntax/#type-annotations)

```sh
caller=crates/fino/examples/type-exports/caller.luau
target/debug/fino check "$caller"
target/debug/fino "$caller"
```

The program prints `12, 14`. Copy both example files to a scratch directory and change `local first: number = totals[1]` to `local first: string = totals[1]`. Checking that copy points at `totals[1]` in the Luau caller.

The declarations fixture imports a Fino `Row` and `Rows` from both Fino and strict handwritten Luau. Both use the same runtime module function. The runtime export table contains the function, and the type aliases are available to the checker. [Declarations fixture](../crates/fino/tests/conformance/declarations.clj)

## Check mixed-language modules

Fino emits strict Luau for `.clj` files. It stages handwritten `.luau` and Luau-compatible `.lua` files with their `--!strict`, `--!nonstrict`, or `--!nocheck` header intact. Files without a mode header use the analyzer's default, `nonstrict`. The checker follows direct literal imports and stages the reachable modules without executing their runtime code. [Luau checking modes](https://luau.org/types/#type-inference-modes)

Relative `require` paths start from the file containing the import. With no extension, Fino looks for a file ending in `.clj`, `.luau`, or `.lua`, or an `init` file with one of those extensions inside the named directory. If multiple files match, write the path and extension explicitly. The shipped standard library uses the `@fino/` namespace.

A file-backed Rust host can supply other `@` aliases through the VM's global `require`, and can inject runtime capabilities through `ctx`. For a checked program, use a typed `ctx` contract for host capabilities or import a local module the checker can resolve. Standalone bundling follows direct literal relative imports and built-in modules. When porting Lua code, check its dependencies on host APIs, package loaders, and Lua libraries against what the target host provides. [Luau compatibility](https://luau.org/compatibility/)

### Analyzer version and parity

`fino check` uses the upstream Luau 0.748 analysis library embedded in Fino. Checks use Fino's resolved module graph and preserve diagnostics at the original Luau or Fino source. For comparisons with upstream, use the standalone `luau-analyze` from the same release. [Pinned VM dependency](../Cargo.lock) · [Vendored analysis library](../vendor/luau-analysis/README.md) · [Luau 0.748 downloads](https://github.com/luau-lang/luau/releases/tag/0.748)

## Validate rows from untyped Lua

The Lua producer returns a row whose fields are only known at runtime. The Fino caller takes the result as `unknown`, checks that it is a table, and reads the two raw fields. It validates each field as a number before constructing the checked `Row` passed to the existing mapper. The `any` binding is limited to the raw table lookups, and each lookup result enters the field check as `unknown`. A value supplied by `__index` cannot satisfy a required raw field. [Untyped producer](../crates/fino/examples/type-exports/legacy-row.lua) · [Fino shape check](../crates/fino/examples/type-exports/from-lua.clj)

```sh
script=crates/fino/examples/type-exports/from-lua.clj
target/debug/fino check "$script"
target/debug/fino "$script"
target/debug/fino "$script" bad-price
```

The valid row prints `12`. The malformed row raises `row.price must be a number` at the guard before the mapper runs.
