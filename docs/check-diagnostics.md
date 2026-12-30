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

With `fino` on your `PATH`, use a POSIX shell to create a strict Luau file in a scratch directory and check it.

<!-- sample: fails=1 -->

```sh
check_dir=$(mktemp -d) && (
    cd "$check_dir" || exit 1
    cat > main.luau <<'LUA'
--!strict
local count: number = "42"
return count
LUA
    fino check main.luau
)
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

## Diagnostic fields and Rust API

Each diagnostic carries `severity`, `code`, and `message`. A known source file adds `path`, and an authored source location adds `range`. A failed file open reports the path alongside the error details. The message contains the analyzer's complete diagnostic text, including any continuation lines.

Lines and columns start at 1. Columns count Unicode scalar values, and the end position is exclusive. The JSON range starts at the same authored line and column as the text caret. File paths use the checker's displayed paths, such as the supplied entry path, an imported file's resolved path, or `<eval>.luau`. Fino preserves physical shebang lines and maps positions past rewritten import literals back to the source.

Embedded callers can use `fino::check_file_report` and `fino::check_inline_report` with their `Namespaces` to receive the same report without writing to stderr. The existing `check_file` and `check_inline` APIs return the human-readable result.

```sh
cargo test --locked --test check_json
```

[Diagnostic fixture](../crates/fino/tests/check_json.rs) · [Developer tooling epic #11](https://github.com/joshrotenberg/fino/issues/11)
