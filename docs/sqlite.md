# SQLite provider

`@fino/sqlite` supplies the Luau types and the `with_open` helper. A CLI built with `--features sqlite` grants the opener in its script context and links the SQLite source shipped by `rusqlite`. A Rust host can consume a connection it selected with `fino::sqlite::with_connection`. The host's normal context leaves the opener absent, so granting one database does not grant general file opens. The consuming API replaces that connection's authorizer and progress hooks and closes it when the callback finishes. Escaped connection and transaction handles expire at the end of their callbacks. [rusqlite connection API](https://docs.rs/rusqlite/0.43.0/rusqlite/struct.Connection.html)

```sh
cargo run --locked --features sqlite -- check crates/fino/examples/sqlite.luau
cargo run --locked --features sqlite -- crates/fino/examples/sqlite.luau :memory:
cargo run --locked --features sqlite -- crates/fino/examples/sqlite.luau /path/to/new.sqlite3
```

`with_open(ctx, path, callback)` accepts a file path or `:memory:`. `db:execute` binds a dense positional parameter array and runs one statement without result columns. `db:query` binds the same kind of parameters and materializes a read-only statement's rows as `{columns, rows}`. Column names and row values are ordered, including duplicate column names. Statements use SQLite placeholders such as `?` and `?1`.

| SQLite value | Luau representation |
| --- | --- |
| NULL | Bind `sqlite.null`. Result cells carry `kind = "null"` so array positions stay present. |
| TEXT | UTF-8 string. A TEXT cell containing invalid UTF-8 raises an error. |
| BLOB | `buffer`, preserving byte content and length. |
| INTEGER | `number` for integers in `−(2^53−1)` through `2^53−1`. Bind a full signed 64-bit integer with `sqlite.integer("9223372036854775807")`. Large result integers carry `kind = "integer"` and a decimal string. |
| REAL | `number`. Finite bound numbers outside the safe integer range or with a fractional part are stored as REAL. Binding a whole-number REAL again as a Luau number uses INTEGER. |

`db:transaction(callback)` gives the callback a scoped statement handle. A successful callback commits. Callback failures and active evaluation deadlines roll back. Fino prevents a caught SQLite `OR ROLLBACK` error from making later writes outside the transaction. The connection requires a rollback journal and reserves transaction SQL, PRAGMAs, attachments, native extensions, and `VACUUM` for the host. SQLite's progress hook observes Fino deadlines and interrupts during statement evaluation. SQLite's own busy timeout still governs lock waits. [SQLite transaction semantics](https://www.sqlite.org/lang_transaction.html)

```sh
cargo test --locked --features sqlite --test sqlite
```

The same strict Luau fixture runs against in-memory and file-backed databases from the CLI and a Rust-owned Lua VM. It checks bound data, NULL and BLOB round trips, the full signed integer representation, callback rollback, commit, and query deadlines. Rust reopens the database files to verify committed rows and the absence of rolled-back writes. An embedding can set its connection options before transferring ownership. On macOS arm64 both paths used bundled SQLite 3.54.1. The CLI reported that version from `sqlite_version()` and `otool` showed no dynamic SQLite library.

[Luau fixture](../crates/fino/examples/sqlite.luau) · [Tests](../crates/fino/tests/sqlite.rs) · [Networking and data epic #10](https://github.com/joshrotenberg/fino/issues/10)
