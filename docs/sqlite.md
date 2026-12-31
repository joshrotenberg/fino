# SQLite provider

`@fino/sqlite` supplies the Luau types and the `with_open` and `with_snapshot` helpers. A CLI built with the `sqlite` feature, which is on by default, grants the opener in its script context and links the SQLite source shipped by `rusqlite`. A Rust host can consume a connection it selected with `fino::sqlite::with_connection`. The host's normal context leaves the opener absent, so granting one database does not grant general file opens. The consuming API replaces that connection's authorizer and progress hooks and closes it when the callback finishes. Escaped connection and transaction handles expire at the end of their callbacks. [rusqlite connection API](https://docs.rs/rusqlite/0.43.0/rusqlite/struct.Connection.html)

<!-- sample: checkout -->

```sh
cargo run --locked -- check crates/fino/examples/sqlite.luau
cargo run --locked -- crates/fino/examples/sqlite.luau :memory:
cargo run --locked -- crates/fino/examples/sqlite.luau new.sqlite3
```

`with_open(ctx, path, callback, options)` accepts a file path or `:memory:`. The optional `options` table is described under [Share a database file with other processes](#share-a-database-file-with-other-processes). `db:execute` binds a dense positional parameter array and runs one statement without result columns. It returns the rows that the statement itself inserted, updated or deleted, without those of triggers, foreign key actions and `REPLACE` conflicts, and `0` for every other statement. `db:query` binds the same kind of parameters and materializes a statement's rows as `{columns, rows}`. The statement reads, or it is an `INSERT`, `UPDATE` or `DELETE` with `RETURNING`. SQLite makes all changes of such a write before it returns the first row, so Fino runs the write in its own transaction, or in a savepoint inside `db:transaction`. An error, a deadline or an interrupt before the last row is read undoes the whole statement. The changes of an `INSERT OR FAIL` that fails are undone too, while `db:execute` keeps its earlier rows. A read-only handle refuses every write. Column names and row values are ordered, including duplicate column names. `sqlite.records(result)` returns the rows as tables by column name and raises an error for a duplicate name. `sqlite.text(cell)` and `sqlite.number(cell)` return a typed value, or `nil` for NULL, and raise an error for a cell of another type. `sqlite.is_null(cell)` tests for NULL. Statements use SQLite placeholders such as `?` and `?1`.

`with_snapshot(ctx, path, callback)` opens an existing database file and copies a coherent snapshot to a private, writable temporary database. The source closes before the callback begins. Queries and writes inside the callback use the copy, and the scoped connection expires when the callback ends. Allow temporary disk space comparable to the source database. On Unix, Fino tries `SQLITE_TMPDIR`, `TMPDIR`, then the standard system temporary directories. The resolved directory and its ancestors must belong to the user or root. Group- or world-writable directories must have the sticky bit set. Fino reports an error if none of the candidates is suitable and writable. Fino keeps the copy and its SQLite sidecars together. Callback success and error unwinding remove that directory. A hard process kill can leave it for operating-system cleanup.

On Windows, Fino creates the snapshot directory in the system temporary directory, which `TMP` or `TEMP` normally sets. The directory's access control list grants access to the current user only and takes no permissions from the parent, so the parent can be one that other users can write to. SQLite creates the copy and its sidecars there. Fino reads the list back and reports an error before copying if it differs, as on a file system without access control lists. During the callback, no other process can rename or replace the directory. An administrator can still take ownership of the files.

On Windows, SQLite also keeps its temporary data for the snapshot in process memory: large sorts, `GROUP BY`, temporary tables and indexes, and statement rollback. Its temporary files would otherwise go directly into the system temporary directory with the permissions of that directory. Fino sets no limit on this memory. A query that sorts a large table can need memory comparable to the sorted data. An index in the sort order, or a smaller result per query, avoids that. The setting applies to `with_snapshot` only. `with_open` and `with_read_only` use temporary files on Windows, so set `TMP` to a directory restricted to the current user when they run such statements on private data.

| SQLite value | Luau representation |
| --- | --- |
| NULL | Bind `sqlite.null`. Result cells carry `kind = "null"` so array positions stay present. |
| TEXT | UTF-8 string. A TEXT cell containing invalid UTF-8 raises an error. |
| BLOB | `buffer`, preserving byte content and length. |
| INTEGER | `number` for integers in `−(2^53−1)` through `2^53−1`. Bind a full signed 64-bit integer with `sqlite.integer("9223372036854775807")`. Large result integers carry `kind = "integer"` and a decimal string. |
| REAL | `number`. Finite bound numbers outside the safe integer range or with a fractional part are stored as REAL. Binding a whole-number REAL again as a Luau number uses INTEGER. |

`db:transaction(callback)` gives the callback a scoped statement handle. A successful callback commits. Callback failures and active evaluation deadlines roll back. A table raised in this callback, or in the callback of an opener such as `with_open`, is the same table when `pcall` returns it outside. A script can roll back with `error({code = "refused"})` and read `code` afterward. The same holds for numbers, booleans and other Luau values, but not for strings and error objects. A raised string arrives as an error object, and in the `fino` command `tostring` returns its message. An error object that a script catches and raises again arrives as a new error object with the same cause. Fino prevents a caught SQLite `OR ROLLBACK` error from making later writes outside the transaction. The connection requires a rollback journal and reserves transaction SQL, PRAGMAs, attachments, native extensions, and `VACUUM` for the host. Script SQL cannot run any `PRAGMA`. The schema version and the journal mode are available as methods, described under [Own a database file](#own-a-database-file). SQLite's progress hook observes Fino deadlines and interrupts during statement evaluation. Lock waits on connections Fino opens are bounded as described in the next section. [SQLite transaction semantics](https://www.sqlite.org/lang_transaction.html)

While the callback runs, every method of the connection itself raises an error that names the callback's argument, also from a coroutine or another task, and also after SQLite rolled the transaction back. Transactions on two connections can run inside each other. They are independent: an inner transaction that has committed stays when the outer one fails, and an inner error that the outer callback catches leaves the outer one open. An uncaught error, a deadline or `process.exit` in the inner callback undoes both. SQLite does not make two files change together. If both connections use one file, the inner one waits for a lock that the outer one cannot release, and raises `database is locked`.

```sh
cargo test --locked --test sqlite
```

The same strict Luau fixture runs against in-memory and file-backed databases from the CLI and a Rust-owned Lua VM. It checks bound data, NULL and BLOB round trips, the full signed integer representation, callback rollback, commit, and query deadlines. Rust reopens the database files to verify committed rows and the absence of rolled-back writes. An embedding can set its connection options before transferring ownership. On macOS arm64 both paths used bundled SQLite 3.54.1. The CLI reported that version from `sqlite_version()` and `otool` showed no dynamic SQLite library.

[Luau fixture](../crates/fino/examples/sqlite.luau) · [Tests](../crates/fino/tests/sqlite.rs) · [Networking and data epic #10](https://github.com/joshrotenberg/fino/issues/10)

## Search text

SQLite's FTS5, FTS4, FTS3 and R*Tree modules are part of Fino. Their tables can be created, written, searched, renamed and dropped, inside and outside a transaction. `with_read_only` and `with_snapshot` can search them. External content tables, `fts5vocab` and the FTS5 commands such as `rebuild`, `optimize`, `integrity-check` and `delete-all` work as [SQLite describes them](https://www.sqlite.org/fts5.html).

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_open(ctx, "notes.db", function(db)
    db:execute("CREATE VIRTUAL TABLE notes USING fts5(title, body, tokenize = 'porter unicode61')")
    db:execute("INSERT INTO notes VALUES ('Release', 'Run every test before a release.'), ('Garden', 'Water the tomatoes.')")
end)
sqlite.with_read_only(ctx, "notes.db", function(db)
    local found = db:query([[
        SELECT title, highlight(notes, 1, '[', ']') AS body
        FROM notes WHERE notes MATCH ? ORDER BY rank
    ]], {'"running" "tests"'})
    for _, note in sqlite.records(found) do
        print(note.title, note.body)
    end
end)
```

<!-- sample: output -->

```text
Release	[Run] every [test] before a release.
```

- `db:execute` returns the rows of the table itself. The total of `tx:execute_many` also includes the internal tables of the index. A command such as `INSERT INTO notes (notes) VALUES ('rebuild')` counts as one row.
- `RETURNING rowid` gives `-1`, as [SQLite documents](https://www.sqlite.org/lang_returning.html). Use `SELECT last_insert_rowid()`.
- The modules read `PRAGMA data_version` and `PRAGMA page_size` for their own use, and Fino allows that. The same PRAGMAs, and the `pragma_` functions, are refused in the SQL of a script. After a statement that names `pragma_page_size`, R*Tree tables can no longer be created on that connection.
- `SELECT optimize(t)` of FTS3 and FTS4 raises `authorization denied`, because it opens a savepoint. `INSERT INTO t (t) VALUES ('optimize')` does the same work.
- The SQL function `fts3_tokenizer` is refused, because it takes a native address. The built-in tokenizers work.

The cookbook script [markdown-search](../crates/fino/examples/cookbook/markdown-search.luau) searches a directory of Markdown files.

## Share a database file with other processes

Another connection can hold a lock the script needs. Three parts of the API cover that case.

**Wait for the lock.** `with_open` and `with_read_only` take an optional fourth argument, `{busy_timeout = N}`. It is the longest time one lock wait may take, in seconds, with fractions. The default is 5. Zero fails at once. The value must be a finite number, zero or greater. The wait also ends at the active Fino deadline and on an interrupt, and then the script sees the deadline or interrupt error instead of a lock failure.

The timeout applies only where SQLite calls its busy handler. SQLite skips the handler when waiting could deadlock, and the call then fails with `busy` at once, before the timeout expires. The common case is a deferred transaction that has read and then writes while another connection holds the write lock. [SQLite busy handler](https://www.sqlite.org/c3ref/busy_handler.html)

In strict mode, `with_open`, `with_read_only` and `db:transaction` reject an empty options literal (`{}`) passed directly. Leave the options out, or annotate the table first: `local options: sqlite.OpenOptions = {}` for the two openers and `local options: sqlite.TransactionOptions = {}` for `db:transaction`. A literal with a field in it needs no annotation. In a literal that sets both `busy_timeout` and `synchronous`, the checker accepts a wrong type for one of them, such as `synchronous = "off"`, and the call raises an error when it runs. Annotate the table with `sqlite.OpenOptions` to have both checked. [Checker limit #302](https://github.com/joshrotenberg/fino/issues/302)

**Take the write lock first.** `db:transaction(callback, {mode = "immediate"})` starts the transaction with the write lock, waiting up to the busy timeout for it. Use it for any transaction that reads and then writes. A deferred transaction takes the write lock at its first write. If it has already read and another connection holds the write lock, SQLite fails that write at once without waiting, and no busy timeout changes that. An immediate transaction avoids this upgrade failure. Its commit can still meet contention, for example from a reader in rollback-journal mode, and waits up to the busy timeout. `mode = "deferred"` asks for a deferred transaction. Without `mode`, a connection opened by Fino is deferred, and a connection supplied by a Rust host uses the default that host configured. [SQLite transaction modes](https://www.sqlite.org/lang_transaction.html#deferred_immediate_and_exclusive_transactions)

**Tell a lock failure apart.** `sqlite.failure(ctx, err)` takes a value caught by `pcall` and returns `{kind, message}` for a lock failure and `nil` for anything else. It classifies by the primary SQLite result code, through any number of callbacks the error passed.

| `kind` | SQLite code | Meaning |
| --- | --- | --- |
| `"busy"` | `SQLITE_BUSY` | Another connection holds the lock. The wait ran out, or SQLite did not wait. Retrying is reasonable. |
| `"locked"` | `SQLITE_LOCKED` | A conflict inside one connection or between shared-cache connections. Waiting does not help. |

A failure that leaves `db:transaction` has rolled the transaction back, so retry the whole `db:transaction` or `with_open` call and not the single statement.

<!-- before
local sqlite = require("@fino/sqlite")
local database, name = "visits.db", "ada"
sqlite.with_open(ctx, database, function(db)
    db:execute("CREATE TABLE IF NOT EXISTS visits (name TEXT PRIMARY KEY, count INTEGER NOT NULL)")
end)
-->
<!-- sample: wrap=ctx -->

```luau
local function visit(db: sqlite.Connection): number
    return db:transaction(function(tx): number
        local found = tx:query("SELECT count FROM visits WHERE name = ?1", {name}).rows[1]
        local previous = if found then found[1] else 0
        assert(type(previous) == "number", "count is not a number")
        tx:execute("INSERT INTO visits VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET count = ?2", {name, previous + 1})
        return previous + 1
    end, {mode = "immediate"})
end

local ok, count = pcall(sqlite.with_open, ctx, database, visit, {busy_timeout = 10})
local failure = if ok then nil else sqlite.failure(ctx, count)
if failure and failure.kind == "busy" then
    -- Retry the call, or report the run as retryable.
end
```

Script SQL still cannot set these. `PRAGMA busy_timeout`, `BEGIN IMMEDIATE` and every other `PRAGMA` and transaction statement are refused with `not authorized`. One authorizer action covers every pragma, so allowing it would also allow `journal_mode = OFF` and `writable_schema`. A script-issued `BEGIN` or `COMMIT` would break the commit and rollback that `db:transaction` owns. The host sets the wait through SQLite's busy handler API and issues `BEGIN IMMEDIATE` itself.

The bounded wait holds for connections Fino opens and for host connections that opt in. `fino::sqlite::with_connection` leaves the host connection's busy handler in place, so its lock waits follow the host's setting and are not cut short by the Fino deadline. `fino::sqlite::with_connection_with_options` with `ConnectionOptions::default().busy_timeout(duration)` replaces the handler with the bounded one. `with_owned_file` and `with_snapshot` keep their own lock handling.

<!-- sample: checkout -->

```sh
cargo run --locked -- crates/fino/examples/sqlite-busy.luau visits.db ada
```

[Shared database example](../crates/fino/examples/sqlite-busy.luau)

## Own a database file

A script that creates and migrates its own file needs two settings that SQLite exposes only as PRAGMAs. Fino offers them as methods on the scoped handles. The host runs the fixed statement, and script SQL stays unable to run a `PRAGMA`.

| Method | On | Does |
| --- | --- | --- |
| `user_version()` | connection, transaction, reader | Returns the schema version, SQLite's `user_version`. A new file has 0. |
| `set_user_version(n)` | transaction | Sets it. `n` is a whole number from -2147483648 to 2147483647. |
| `journal_mode()` | connection, reader | Returns the journal mode of the main database in lowercase, such as `"delete"` or `"wal"`. |
| `set_journal_mode(mode)` | connection | Sets it to `"delete"` or `"wal"`. |

**Schema version.** `tx:set_user_version` exists only on the transaction, so a migration and its version commit or roll back together. If the callback fails, both are undone. After SQLite has rolled the transaction back, for example on a caught `OR ROLLBACK` conflict, both transaction methods raise an error instead of acting outside the transaction. A tool can open a file with `with_read_only`, read the version and refuse a file written by a newer release without holding write access.

<!-- before
local sqlite = require("@fino/sqlite")
local path = "visits-schema.db"
-->
<!-- sample: wrap=ctx -->

```luau
local SCHEMA = 2
sqlite.with_open(ctx, path, function(db)
    db:transaction(function(tx)
        local version = tx:user_version()
        assert(version <= SCHEMA, "this file was written by a newer release")
        if version < 1 then
            tx:execute("CREATE TABLE visits (name TEXT PRIMARY KEY, count INTEGER NOT NULL)")
        end
        if version < 2 then
            tx:execute("ALTER TABLE visits ADD COLUMN seen TEXT")
        end
        if version < SCHEMA then
            tx:set_user_version(SCHEMA)
        end
    end, {mode = "immediate"})
end)
```

`mode = "immediate"` matters when two processes can open the file at the same time. The transaction takes the write lock before it reads the version, so a second first run waits and then sees the version that the first one committed. In a deferred transaction both could read version 0, and the later write would fail at once instead of waiting. Keep every statement that creates or changes a table inside the transaction, after the version check. A file from a newer release is then refused without a change.

**Journal mode.** Call `db:set_journal_mode("wal")` first in the `with_open` callback to create a file in WAL mode or to convert an existing one. The mode is stored in the file, so later opens need no call, and repeating the call is harmless. The connection must be idle: SQLite cannot change the mode inside a transaction. The change applies to the main database only. If SQLite keeps another mode, the method raises an error that names it. A `:memory:` database always reports `"memory"`. [SQLite journal modes](https://www.sqlite.org/pragma.html#pragma_journal_mode) · [WAL](https://www.sqlite.org/wal.html)

A script can set `"delete"` and `"wal"`. Both keep rollback and crash recovery. `"off"` has no rollback, which `db:transaction` depends on, and Fino refuses to open a connection in that mode. `"memory"` can corrupt the file when a commit is interrupted. `"truncate"` and `"persist"` are not offered. `journal_mode()` still reports any mode a file from another program is in.

Changing the journal mode needs the file to itself. When another connection has the file open or holds a lock, the switch can fail at once with `database is locked`. SQLite's busy timeout applies only where SQLite invokes the busy handler, and a journal-mode switch is not always such a place. Set the mode when the file is created, before other processes use it.

`with_owned_file` handles refuse `set_journal_mode`, because the owner's locking is built for the mode the file has. They support the schema version methods. On a `with_snapshot` connection every change, including the journal mode and the schema version, applies to the private copy and never to the source. The remaining connection settings stay with the host.

**Synchronous level.** Pass `{synchronous = "normal"}` as the options of `with_open` to sync the file to disk less often than the default, `"full"`. The setting belongs to the connection, so pass it at each open. In WAL mode, `"normal"` keeps the file consistent, and a power loss or an operating system crash can undo the most recent commits. In `"delete"` mode, `"normal"` also leaves a small chance that a power loss at the wrong moment corrupts the file on an older filesystem, so use it with WAL. A crash of the Fino process alone loses no commit at either level. `"off"` and every other value raise an error, and script SQL cannot run `PRAGMA synchronous`. `with_read_only` accepts the option, but a connection that never writes has nothing to sync. [SQLite synchronous levels](https://www.sqlite.org/pragma.html#pragma_synchronous)

<!-- before
local sqlite = require("@fino/sqlite")
local path, name = "synchronous.db", "ada"
sqlite.with_open(ctx, path, function(db)
    db:execute("CREATE TABLE visits (name TEXT PRIMARY KEY, count INTEGER NOT NULL)")
end)
-->
<!-- sample: wrap=ctx -->

```luau
sqlite.with_open(ctx, path, function(db)
    db:set_journal_mode("wal")
    db:transaction(function(tx)
        tx:execute("INSERT INTO visits VALUES (?1, 1)", {name})
    end)
end, {synchronous = "normal"})
```

Use `sqlite.with_read_only(ctx, path, callback, options)` to open the main database file read-only. The callback receives a scoped reader with `query`, `user_version` and `journal_mode`. An embedding host can omit this capability, in which case the wrapper fails before opening the file.

In write-ahead logging (WAL) mode, SQLite may create `-wal` and `-shm` sidecar files next to the database even for a `SELECT`. If the required sidecars are missing and SQLite cannot write to the directory, the read can fail. [SQLite’s read-only WAL requirements](https://www.sqlite.org/wal.html#read_only_databases)

On POSIX, `sqlite.with_owned_file(ctx, path, validate, use)` runs a callback on a single, exclusively owned database connection. Passing `nil` for `validate` creates a new, private file. To reopen an existing file, supply a validation callback that receives a query-only reader on a private recovery copy. Validation runs before crash recovery can change the original. Use a stable path in a caller-controlled directory and access the owned file only through the supplied connection during the callback. The owner holds the ordinary POSIX SQLite lock across validation and every page commit. The lock ends when the scoped operation returns, including when an embedding host keeps an idle connection open.

## Batch an agent journal page

`tx:execute_many(sql, rows)` prepares one statement and binds each row in order. It uses the same positional parameters and statement restrictions as `execute`. Pass a dense array of parameter arrays. The result is the change in SQLite's connection-wide row count during the batch, including writes from triggers and foreign key actions. An empty batch or a batch that only creates indexes returns zero. Let any batch error leave the transaction callback so Fino rolls back the batch and other writes in that callback together. If the callback catches an error and returns normally while the transaction is still active, earlier successful writes can commit. [SQLite total row count](https://www.sqlite.org/c3ref/total_changes.html)

The journal fixture writes the page and its cursor in the same transaction. The failed run inserts one event before it hits a duplicate key. Its cursor update and that first insert roll back together. Each command below starts a new process. The source is synthetic and exposes stable cursors across restarts.

<!-- sample: checkout -->

```sh
cargo build --locked -p fino
fixture=crates/fino/examples/sqlite-agent-journal.luau
target/debug/fino "$fixture" seed journal.sqlite3
```

<!-- sample: output -->

```text
saved cursor 2 from 0
```

The next run fails on the duplicate key.

<!-- sample: checkout fails=1 -->

```sh
target/debug/fino "$fixture" fail journal.sqlite3
```

<!-- sample: stderr -->

```text
UNIQUE constraint failed: events.run_id, events.sequence
stack traceback:
...
```

The journal still has cursor 2 and events 1 and 2. A resumed run reads after cursor 2 and saves cursor 4.

<!-- sample: checkout -->

```sh
target/debug/fino "$fixture" replay journal.sqlite3
target/debug/fino "$fixture" resume journal.sqlite3
target/debug/fino "$fixture" replay journal.sqlite3
```

<!-- sample: output -->

```text
cursor 2 running
1 started
2 text planning
saved cursor 4 from 2
cursor 4 succeeded
1 started
2 text planning
3 text resumed
4 finished succeeded
```

[Runnable journal fixture](../crates/fino/examples/sqlite-agent-journal.luau) · [Cross-process test](../crates/fino/tests/sqlite.rs)

## Resume a live Codex session

The live example uses an authenticated Codex CLI with paginated app-server history. Each checkpoint stores the last imported item ID with the provider’s next-page token and page size in the same transaction as the event batch. This includes the first checkpoint. A fresh process reopens the thread with `thread/resume` and continues the saved page traversal. Once a traversal ends, the next catch-up starts after the last item ID to pick up new events. For an older journal with only an item ID, the example checks the ordered prefix against provider history to recover its continuation. A primary key on the turn and item IDs rejects duplicate inserts. [Codex app-server protocol](https://developers.openai.com/codex/app-server#list-thread-items)

Run it from the repository root with a Fino binary built with SQLite. The smoke was verified with Codex CLI 0.176.0. Only the seed and follow-up send model prompts.

<!-- sample: skip="it needs an authenticated Codex CLI and sends prompts to a model" -->

```sh
fixture=crates/fino/examples/sqlite-agent-journal-live.luau
scratch=$(mktemp -d)
db="$scratch/journal.sqlite3"
codex_bin=$(command -v codex)
fino=target/debug/fino

"$fino" check "$fixture"
"$fino" "$fixture" seed "$db" "$scratch" "$codex_bin" fino-lilac-73
"$fino" "$fixture" catch-up "$db" "$scratch" "$codex_bin"
"$fino" "$fixture" catch-up "$db" "$scratch" "$codex_bin" # Zero new items
"$fino" "$fixture" follow-up "$db" "$scratch" "$codex_bin"
"$fino" "$fixture" catch-up "$db" "$scratch" "$codex_bin" # Zero new items on either turn
"$fino" "$fixture" replay "$db"
```

The seed waits for the native turn to finish, commits just its first stored item, and exits. A new process retrieves the remaining items. The follow-up test asks Codex to recall a marker from the first turn without supplying it again. Offline replay needs only the database. It takes an online SQLite backup in 64-page steps, then reads at most four payloads at a time from a private temporary database. The source is closed before the first output line, so a slow consumer lets writers commit in either rollback or WAL mode. Backup checks cancellation between steps and stops after five seconds without advancing past the furthest copied page, including when concurrent commits keep restarting it. Closing the source leaves existing WAL frames for the writer to checkpoint. Replay prints one JSON array per item, ordered by turn ordinal and item position. Each row contains `[turnOrdinal, position, itemId, kind, text, payload]`. The first five fields retain their original format, including `{"kind":"null"}` for absent text. The sixth field is the complete stored item object, including nested user content and command output.

[Live journal example](../crates/fino/examples/sqlite-agent-journal-live.luau)

### Kill Fino during a live turn

This opt-in smoke runs Codex app-server separately on a temporary loopback WebSocket. It starts a real turn in a read-only scratch workspace and holds a shell command at a file gate. By default, the verifier sends Fino `SIGKILL` once it commits the first item. With `--before-first-checkpoint`, it kills Fino after it saves the thread and turn IDs, while the journal has zero items and a NULL cursor. Recovery then starts at the beginning of the turn. The tab-separated status output uses an empty field for an absent cursor. A fresh Fino process reconnects while the saved turn is still active. The verifier then opens the gate, waits for completion, and checks the catch-up.

<!-- sample: skip="it needs an authenticated Codex CLI and sends prompts to a model" -->

```sh
cargo build --locked -p fino
python3 crates/fino/examples/verify-sqlite-agent-crash.py --fino target/debug/fino
```

The verifier requires Python 3.11+ on POSIX and uses Python’s enabled assertions. A minimal live turn contains the user message, gate command, and final reply. The verifier checks the reported recovery count against the rows added, then compares the ordered IDs and full item payloads in SQLite with a second read that starts from the beginning and follows only Codex’s continuation tokens. The deterministic pagination test checks the provider continuation tokens and page sizes across process restarts, compares every ordered payload with the independent audit, and verifies zero additions on another retry. It covers first checkpoints with and without a pending token and an older journal with only an item ID. On macOS with Codex CLI 0.176.0, one item survived the kill, three were recovered, and a further fresh process imported zero items. Codex app-server stays alive throughout. The audit covers persisted items. Transient streaming notifications such as individual token deltas have no cursor in this example. [Crash verifier](../crates/fino/examples/verify-sqlite-agent-crash.py) · [Pagination fixture](../crates/fino/examples/sqlite-agent-journal-pagination.luau)
