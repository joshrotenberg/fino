# Checker diagnostics for scripts and editors

`fino check --json` writes one diagnostic report to stdout. A check with warnings alone exits `0`. A check that fails exits `1`. Successful checks with no diagnostics emit `{"ok":true,"diagnostics":[]}`. Incorrect command syntax still reports usage on stderr.

`fino check -h` and `fino check --help` print usage, including after `--json`. To check a local source entry named `-h` or `--help`, pass its path as `./-h` or `./--help`. For example, `fino check --json ./--help` produces a diagnostic report for the entry.

<!-- before
printf 'print("ok")\n' > script.luau
-->
<!-- sample: -->

```sh
fino check --json script.luau
fino check --json -e 'local unused = 1; return 2'
```

## Find and fix a type error

With `fino` on your `PATH`, use a POSIX shell to create a strict Luau file in a scratch directory.

```sh
check_dir=$(mktemp -d)
cat > "$check_dir/main.luau" <<'LUA'
--!strict
local count: number = "42"
return count
LUA
```

Check it.

<!-- sample: fails=1 -->

```sh
(cd "$check_dir" && fino check main.luau)
```

The quotes make `"42"` a string. The annotation on `count` requires a number. Fino exits `1` and points to the opening quote on stderr.

<!-- sample: stderr -->

```text
main.luau:2:23: TypeError: Expected this to be 'number', but got 'string'
local count: number = "42"
                      ^
```

Check the same file with `--json`. Fino still exits `1` and writes the diagnostic to stdout.

<!-- sample: fails=1 -->

```sh
(test -n "${check_dir:-}" && cd "$check_dir" && fino check --json main.luau)
```

<!-- sample: output -->

```json
{"ok":false,"diagnostics":[{"severity":"error","code":"TypeError","message":"Expected this to be 'number', but got 'string'","path":"main.luau","range":{"start":{"line":2,"column":23},"end":{"line":2,"column":27}}}]}
```

The range covers `"42"` on line 2, from column 23 up to but excluding column 27. Remove the quotes on that line and check again.

```sh
(
    test -n "${check_dir:-}" &&
    cd "$check_dir" &&
    sed -i.bak '2s/"42"/42/' main.luau &&
    fino check --json main.luau
)
```

Fino now exits `0` and writes this report to stdout.

<!-- sample: output -->

```json
{"ok":true,"diagnostics":[]}
```

## Option keys and module functions

Luau accepts a table with extra fields where a table type is expected. Fino's checker is stricter about the option tables of its standard modules, because an unknown key there is a mistake. It is an error in strict and nonstrict files, including files with no mode line.

Most providers also reject the key when the script runs. `tcp.connect`, the `mcp` functions and the settings of `@fino/lua-wrapper-host` ignore it, so for them this check is the only warning. `tcp.connect(ctx, scope, host, port, {ssl = true})` connects without TLS, because the option is `tls`.

<!-- before
--!strict
-- fino: script
local process = require("@fino/process")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)
-->
<!-- sample: name=main.luau check=1 -->

```luau
process.run(ctx, argv, {timeout = 1000})
```

<!-- sample: stderr -->

```text
main.luau:6:25: TypeError: Unknown option 'timeout'. Did you mean 'timeout_ms'? Accepted options: cwd, env, input, max_output, stderr, stdout, timeout_ms
...
```

The check covers a table literal with a known option type: a call argument, a nested option table, an annotated local such as `local options: process.RunOptions = {...}`, a return value with an annotated type, and either branch of an `if` expression. The check does not cover:

- A table that is stored in an unannotated variable first, passed through `pcall`, `table.freeze` or another function, or written as `given or {timeout = 1}` in an argument. A strict file still gets the analyzer's general type error for some of these. In a nonstrict file only the provider can report the key.
- Computed keys such as `{[name] = 1}`.
- A context or module value typed as `any`.
- Files with `--!nocheck`.
- Record types that are not option tables, such as an HTTP header or an agent request.

Cast the literal with `:: any` to skip the check, for a host whose provider accepts more keys.

In a strict file, a name that a standard module does not export is reported with the module and the closest export.

<!-- sample: name=main.luau check=1 -->

```luau
--!strict
-- fino: script
local io = require("@fino/io")
local ctx = require("@fino/host").arguments(...)
io.write_lin(ctx, "hello")
```

<!-- sample: stderr -->

```text
main.luau:5:1: TypeError: Module '@fino/io' has no 'write_lin'. Did you mean 'write_line'?
...
```

[Diagnostic tests](../crates/fino/tests/check_stdlib.rs)

## Diagnostic fields and Rust API

Each diagnostic carries `severity`, `code`, and `message`. A known source file adds `path`, and an authored source location adds `range`. A failed file open reports the path alongside the error details. The message contains the analyzer's complete diagnostic text, including any continuation lines.

Lines and columns start at 1. Columns count Unicode scalar values, and the end position is exclusive. The JSON range starts at the same authored line and column as the text caret. File paths use the checker's displayed paths, such as the supplied entry path, an imported file's resolved path, or `<eval>.luau`. Fino preserves physical shebang lines and maps positions past rewritten import literals back to the source.

Embedded callers can use `fino::check_file_report` and `fino::check_inline_report` with their `Namespaces` to receive the same report without writing to stderr. The existing `check_file` and `check_inline` APIs return the human-readable result.

```sh
cargo test --locked --test check_json
```

[Diagnostic fixture](../crates/fino/tests/check_json.rs) · [Developer tooling epic #11](https://github.com/joshrotenberg/fino/issues/11)
