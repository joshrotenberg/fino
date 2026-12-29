# Cookbook

Ten small scripts for everyday jobs, written against the public Fino API. Each one is a single file in strict mode. Run a script with `fino FILE` and check it with `fino check FILE`. The commands below assume a `fino` built with the `mcp` and `sqlite` features and this directory as the working directory.

| Script | Job | Example |
| --- | --- | --- |
| [git-log.luau](git-log.luau) | Run an external command and reshape its output as JSON | `fino git-log.luau 3` |
| [json-reshape.luau](json-reshape.luau) | Read a JSON array on stdin and keep the named fields | `fino json-reshape.luau name id < rows.json` |
| [dir-summary.luau](dir-summary.luau) | Walk a directory and total file sizes by extension | `fino dir-summary.luau .` |
| [http-fetch.luau](http-fetch.luau) | Fetch a URL with a deadline and print one JSON field | `fino http-fetch.luau http://127.0.0.1:8000/doc.json name` |
| [flags.luau](flags.luau) | Parse flags and positional arguments and print help | `fino flags.luau --shout --times 2 fino` |
| [config-edit.luau](config-edit.luau) | Bump an integer in a TOML file and leave the rest as written | `fino config-edit.luau app.toml` |
| [pipeline.luau](pipeline.luau) | Run a pipeline of child processes with a deadline | `fino pipeline.luau notes.txt` |
| [csv-group.luau](csv-group.luau) | Group CSV rows by one column and total another | `fino csv-group.luau prices.csv kind price` |
| [sqlite-counter.luau](sqlite-counter.luau) | Keep state between runs in SQLite | `fino sqlite-counter.luau visits.db ada` |
| [mcp-tool.luau](mcp-tool.luau) | Serve one MCP tool over stdio | `fino --mcp mcp serve --root . mcp-tool.luau` |

## Notes

- `config-edit.luau` changes the digits of one line and checks the result by decoding it again. Encoding the decoded document would drop comments, key order and `[table]` headers, and would turn date values into strings.
- `git-log.luau`, `pipeline.luau` and the tests need a Unix system with `git`, `tr`, `sed`, `sort` and `wc` on `PATH`.
- A failed script exits with status 1 and prints the error with a stack traceback.

[Integration tests](../../tests/cookbook.rs) · [Friction notes in #195](https://github.com/joshrotenberg/fino/issues/195)
