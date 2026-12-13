# Checker diagnostics for scripts and editors

`fino check --json` writes one diagnostic report to stdout. A check with warnings alone exits `0`. A check that fails exits `1`. Successful checks with no diagnostics emit `{"ok":true,"diagnostics":[]}`. Incorrect command syntax still reports usage on stderr.

`fino check -h` and `fino check --help` print usage, including after `--json`. To check a local source entry named `-h` or `--help`, pass its path as `./-h` or `./--help`. For example, `fino check --json ./--help` produces a diagnostic report for the entry.

```sh
fino check --json script.luau
fino check --json -e 'local unused = 1; return 2'
```

Each diagnostic carries `severity`, `code`, and `message`. A known source file adds `path`, and an authored source location adds `range`. For example, a failed file open includes its path alone. The message contains the analyzer's complete diagnostic text, including any continuation lines.

```json
{
  "ok": false,
  "diagnostics": [
    {
      "severity": "error",
      "code": "TypeError",
      "message": "Expected this to be 'number', but got 'string'",
      "path": "main.luau",
      "range": {
        "start": {"line": 3, "column": 92},
        "end": {"line": 3, "column": 97}
      }
    }
  ]
}
```

Lines and columns start at 1. Columns count Unicode scalar values, and the end position is exclusive. The JSON range starts at the same authored line and column as the text caret. File paths use the checker's displayed paths, such as the supplied entry path, an imported file's resolved path, or `<eval>.luau`. Fino preserves physical shebang lines and maps positions past rewritten import literals back to the source.

Embedded callers can use `fino::check_file_report` and `fino::check_inline_report` with their `Namespaces` to receive the same report without writing to stderr. The existing `check_file` and `check_inline` APIs return the human-readable result.

```sh
cargo test --locked --test check_json
```

[Diagnostic fixture](../crates/fino/tests/check_json.rs) · [Developer tooling epic #11](https://github.com/joshrotenberg/fino/issues/11)
