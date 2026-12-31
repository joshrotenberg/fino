<!-- Generated from crates/fino/reference/sqlite.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# sqlite

Open, query and change SQLite databases.

```luau
local sqlite = require("@fino/sqlite")
```

SQLite itself is part of a default build of Fino. In a build made without the `sqlite` feature, every function that opens a database raises an error.

Each opener takes the script's `ctx`, a path and a callback. It opens the database, calls the callback with a connection, closes the database and returns what the callback returns. The connection stops working when the callback ends. An error in the callback closes the database and continues to the caller.

SQLite values and Luau values correspond as follows:

| SQLite | As a parameter | In a result |
| --- | --- | --- |
| NULL | `sqlite.null` | a table with `kind = "null"` |
| INTEGER | a whole number from -2^63 to below 2^63, or `sqlite.integer` | a number, or a `sqlite.Integer` beyond plus or minus 9007199254740991 |
| REAL | a number with a fraction, or a whole number outside that range | a number |
| TEXT | a string in UTF-8 | a string |
| BLOB | a buffer | a buffer |

A whole number in that range is always stored as INTEGER, also `2.0`, so `SELECT ? / 2` with `1` gives `0`. Write `? / 2.0` for a fraction. SQLite has no boolean and no date type. Store `1` and `0`, and store dates as text such as `2026-01-02` or as seconds.

Some limits apply to every connection:

- One call runs one statement. Two statements in one string raise an error.
- `PRAGMA`, `BEGIN`, `COMMIT`, `ROLLBACK`, `SAVEPOINT`, `ATTACH`, `DETACH`, `VACUUM` and the functions `load_extension` and `fts3_tokenizer` raise an error. The `pragma_` functions, such as `pragma_table_info`, do too. Use `transaction` for transactions, `user_version` and `set_journal_mode` for these two settings, and read `sqlite_schema` to list tables.
- `INSERT`, `UPDATE` and `DELETE` with `RETURNING` run through `query`, which returns the rows. `execute` takes only statements without rows.
- Foreign keys are enforced.
- One statement takes at most 32766 parameters, and one string or blob holds at most 1000000000 bytes.
- When another connection holds a lock, a statement waits up to 5 seconds and then raises `database is locked`. SQLite does not always wait: a transaction that has read and then writes, and `set_journal_mode`, can raise it at once. `busy_timeout` in `sqlite.OpenOptions` changes this time. The whole script waits, including other tasks. `sqlite.failure` recognises the error.
- `task.with_timeout` stops a statement that runs too long and a wait for a lock.
- `scope.wait` from `task.scope` raises an error inside the callbacks of this module.

For full-text search, create a table with `CREATE VIRTUAL TABLE pages USING fts5(title, body)`, fill it with `INSERT`, and search it with `MATCH`. `ORDER BY rank` puts the best match first, and `snippet` cuts out the part that matches. The text after `MATCH` is a small language in which `-`, `*` and `"` have a meaning, so put user input in double quotes and double the quotes inside it. For the id of a new row use `SELECT last_insert_rowid()`, because `RETURNING rowid` gives `-1` for these tables. FTS4, FTS3 and R*Tree tables work too. The internal tables, such as `pages_data`, cannot be changed directly.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

local function quote(word: string): string
    return '"' .. string.gsub(word, '"', '""') .. '"'
end

sqlite.with_open(ctx, ":memory:", function(db)
    db:execute("CREATE VIRTUAL TABLE pages USING fts5(title, body)")
    db:execute("INSERT INTO pages VALUES ('Tea', 'Boil water, then add the tea.'), ('Mugs', 'Wash with hot water.')")
    local found = db:query([[
        SELECT title, snippet(pages, 1, '[', ']', '...', 4) AS part
        FROM pages WHERE pages MATCH ? ORDER BY rank
    ]], {quote("tea")})
    for _, page in sqlite.records(found) do
        print(page.title, page.part)
    end
end)
```

Output:

```text
Tea	...then add the [tea].
```

- [`sqlite.null`](#sqlitenull): Stands for SQL `NULL` in parameters.
- [`sqlite.integer`](#sqliteinteger): Returns a parameter for a whole number of up to 64 bits, written as decimal text.
- [`sqlite.records`](#sqliterecords): Returns the rows of a result as one table for each row, with the column names as keys.
- [`sqlite.is_null`](#sqliteis_null): Returns `true` when a result cell is `NULL` and `false` for every other cell.
- [`sqlite.text`](#sqlitetext): Returns the string in a result cell, and `nil` for a `NULL`.
- [`sqlite.number`](#sqlitenumber): Returns the number in a result cell, and `nil` for a `NULL`.
- [`sqlite.with_open`](#sqlitewith_open): Opens a database file for reading and writing, and creates it when it does not exist.
- [`sqlite.with_snapshot`](#sqlitewith_snapshot): Copies an existing database to a private temporary file and opens the copy.
- [`sqlite.with_read_only`](#sqlitewith_read_only): Opens an existing database for reading.
- [`sqlite.with_owned_file`](#sqlitewith_owned_file): Opens a database file that no other connection can use until the callback ends.
- [`sqlite.failure`](#sqlitefailure): Returns a `Failure` when `err`, a value caught by `pcall`, says that a lock stopped a call.
- Types: [`Null`](#type-null), [`Integer`](#type-integer), [`Result`](#type-result), [`Value`](#type-value), [`Connection`](#type-connection), [`OpenOptions`](#type-openoptions), [`Statements`](#type-statements), [`Transaction`](#type-transaction), [`TransactionOptions`](#type-transactionoptions), [`Reader`](#type-reader), [`Failure`](#type-failure)

## sqlite.null

```luau
sqlite.null: Null
```

Stands for SQL `NULL` in parameters. Luau's `nil` cannot be a parameter, because it would leave a gap in the array.

A `NULL` in a result is a different table with the same content, so `cell == sqlite.null` is `false`, and `if cell then` runs for a `NULL`. Test with `sqlite.is_null`. You can also avoid it in SQL with `coalesce(column, '')` or `column IS NULL`.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_open(ctx, ":memory:", function(db)
    db:execute("CREATE TABLE people (name TEXT, email TEXT)")
    db:execute("INSERT INTO people VALUES (?, ?)", {"Ada", sqlite.null})
    local email = db:query("SELECT email FROM people").rows[1][1]
    print(sqlite.is_null(email), email == sqlite.null)
end)
```

Output:

```text
true	false
```

## sqlite.integer

```luau
sqlite.integer(decimal: string): Integer
```

Returns a parameter for a whole number of up to 64 bits, written as decimal text. Use it for numbers beyond plus or minus 9007199254740991, which a Luau number cannot hold exactly. A result cell with such a number has the same form, so you can pass it back as a parameter.

`integer` does not check the text. The statement that uses it raises an error when the text is not a whole number from -9223372036854775808 to 9223372036854775807.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_open(ctx, ":memory:", function(db)
    db:execute("CREATE TABLE posts (id INTEGER)")
    db:execute("INSERT INTO posts VALUES (?), (?)", {7, sqlite.integer("9223372036854775807")})
    for _, row in db:query("SELECT id FROM posts ORDER BY id").rows do
        local id = row[1]
        if type(id) == "table" and id.kind == "integer" then
            print("large", id.decimal)
        else
            print("number", id)
        end
    end
end)
```

Output:

```text
number	7
large	9223372036854775807
```

## sqlite.records

```luau
sqlite.records(result: Result): {{[string]: Value}}
```

Returns the rows of a result as one table for each row, with the column names as keys. The order of the rows stays the same. The cells are the ones in `result`, which does not change. The type of one such table is `sqlite.Record`. `fino check` does not know the column names, so a wrong name gives `nil`. `sqlite.is_null`, `sqlite.text` and `sqlite.number` raise an error for it.

Raises an error when two columns have the same name, also when there are no rows. Rename one with `AS`. Names that differ only in case are two names. A computed column has its expression as its name, so give it one with `AS` as well.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_open(ctx, ":memory:", function(db)
    db:execute("CREATE TABLE people (name TEXT, age INTEGER)")
    db:execute("INSERT INTO people VALUES ('Ada', 36), ('Grace', NULL)")
    for _, person in sqlite.records(db:query("SELECT name, age FROM people ORDER BY name")) do
        print(person.name, sqlite.number(person.age) or "unknown")
    end
    local ok, message = pcall(function()
        return sqlite.records(db:query("SELECT a.name, b.name FROM people a, people b"))
    end)
    print(ok, string.match(tostring(message), "sqlite%.records.*"))
end)
```

Output:

```text
Ada	36
Grace	unknown
false	sqlite.records: two columns are named "name". Give one another name with AS
```

## sqlite.is_null

```luau
sqlite.is_null(value: Value): boolean
```

Returns `true` when a result cell is `NULL` and `false` for every other cell. Raises an error for `nil`, which a wrong column name gives.

`fino check` does not narrow the type of the cell after `is_null`. Use `sqlite.text` or `sqlite.number` to get a cell with a known type.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

local row = sqlite.with_open(ctx, ":memory:", function(db)
    return db:query("SELECT NULL, '', 0").rows[1]
end)
print(sqlite.is_null(row[1]), sqlite.is_null(row[2]), sqlite.is_null(row[3]))
```

Output:

```text
true	false	false
```

## sqlite.text

```luau
sqlite.text(value: Value): string?
```

Returns the string in a result cell, and `nil` for a `NULL`. Use `or` for a default, or `assert` when the column cannot be `NULL`.

Raises an error for a number, a buffer and an integer, because it converts nothing. Convert in SQL with `CAST(column AS TEXT)`. It also raises for `nil`, which a wrong column name gives.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

local row = sqlite.with_open(ctx, ":memory:", function(db)
    return sqlite.records(db:query("SELECT 'Ada' AS name, NULL AS email, 36 AS age"))[1]
end)
local name: string = assert(sqlite.text(row.name))
print(string.upper(name), sqlite.text(row.email) or "no email")
print(pcall(sqlite.text, row.age))
```

Output:

```text
ADA	no email
false	sqlite.text: expected a string or NULL, got a number
```

## sqlite.number

```luau
sqlite.number(value: Value): number?
```

Returns the number in a result cell, and `nil` for a `NULL`.

Raises an error for a string and a buffer, because it converts nothing. Convert in SQL with `CAST(column AS INTEGER)` or `CAST(column AS REAL)`. It raises for a `sqlite.Integer` beyond plus or minus 9007199254740991 too, which would lose digits as a number. Read its `decimal` field. A smaller one, such as `sqlite.integer("5")`, gives its number. It also raises for `nil`, which a wrong column name gives.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

local row = sqlite.with_open(ctx, ":memory:", function(db)
    return sqlite.records(db:query("SELECT 3 AS amount, NULL AS price, 9007199254740993 AS id"))[1]
end)
local amount: number = assert(sqlite.number(row.amount))
print(amount * 2, sqlite.number(row.price) or 0)
print(pcall(sqlite.number, row.id))
```

Output:

```text
6	0
false	sqlite.number: a number cannot hold the integer 9007199254740993 exactly. Read its decimal field
```

## sqlite.with_open

```luau
sqlite.with_open<R...>(
    ctx: Context,
    path: string,
    use: (Connection) -> R...,
    options: (OpenOptions | {read busy_timeout: number?} | {read synchronous: ("normal" | "full")?})?,
): R...
```

Opens a database file for reading and writing, and creates it when it does not exist. The parent directory must exist. The path `:memory:` gives a new, empty database in memory that is gone when the callback ends.

Each statement outside a transaction is saved at once.

Raises an error when the file cannot be opened, for an empty path and for a path that starts with `file:`. A file that is not a database raises an error as well.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_open(ctx, "tasks.db", function(db)
    db:execute("CREATE TABLE IF NOT EXISTS tasks (id INTEGER PRIMARY KEY, title TEXT, done INTEGER)")
    db:execute("INSERT INTO tasks (title, done) VALUES (?, ?)", {"write docs", 0})
    db:execute("INSERT INTO tasks (title, done) VALUES (?, ?)", {"buy milk", 1})
end)

-- The data is still there when the file is opened again.
local open = sqlite.with_open(ctx, "tasks.db", function(db)
    return db:query("SELECT id, title FROM tasks WHERE done = ?", {0})
end)
for _, row in open.rows do
    print(row[1], row[2])
end
```

Output:

```text
1	write docs
```

## sqlite.with_snapshot

```luau
sqlite.with_snapshot<R...>(ctx: Context, path: string, use: (Connection) -> R...): R...
```

Copies an existing database to a private temporary file and opens the copy. The original is closed before the callback starts, so a long report does not block other programs. You can change the copy. The original keeps its data, and the copy is deleted when the callback ends.

The copy needs about as much free disk space as the original. On Unix it goes to the first suitable directory of `SQLITE_TMPDIR`, `TMPDIR`, `/var/tmp`, `/usr/tmp` and `/tmp`. A directory that other users can change is not suitable unless it has the sticky bit. On Windows it goes to the temporary directory of the user.

Raises an error when the file does not exist or cannot be opened, for `:memory:`, when no temporary directory is suitable, and when the copy makes no progress for 5 seconds because other programs keep locking or changing the database.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_open(ctx, "events.db", function(db)
    db:execute("CREATE TABLE events (name TEXT)")
    db:execute("INSERT INTO events VALUES ('start'), ('debug'), ('stop')")
end)

sqlite.with_snapshot(ctx, "events.db", function(copy)
    copy:execute("DELETE FROM events WHERE name = 'debug'")
    print("copy", copy:query("SELECT count(*) FROM events").rows[1][1])
end)
sqlite.with_read_only(ctx, "events.db", function(db)
    print("original", db:query("SELECT count(*) FROM events").rows[1][1])
end)
```

Output:

```text
copy	2
original	3
```

## sqlite.with_read_only

```luau
sqlite.with_read_only<R...>(
    ctx: Context,
    path: string,
    use: (Reader) -> R...,
    options: (OpenOptions | {read busy_timeout: number?} | {read synchronous: ("normal" | "full")?})?,
): R...
```

Opens an existing database for reading. The callback gets a `Reader`, which has only `query`. The file is never created or changed.

A database in write-ahead logging (WAL) mode may need `-wal` and `-shm` files next to it even for reading. Reading can fail when these files are missing and the directory is not writable.

Raises an error when the file does not exist, and for an empty path or one that starts with `file:`.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_open(ctx, "stock.db", function(db)
    db:execute("CREATE TABLE stock (item TEXT, amount INTEGER)")
    db:execute("INSERT INTO stock VALUES ('tea', 12), ('mugs', 3)")
end)

local total = sqlite.with_read_only(ctx, "stock.db", function(db)
    return db:query("SELECT sum(amount) FROM stock").rows[1][1]
end)
print(total)

local ok, message = pcall(function()
    return sqlite.with_read_only(ctx, "missing.db", function(db)
        return db:query("SELECT 1")
    end)
end)
print(ok, message)
```

Output:

```text
15
false	unable to open database file: missing.db
```

## sqlite.with_owned_file

```luau
sqlite.with_owned_file<R...>(
    ctx: Context,
    path: string,
    validate: ((Reader) -> ())?,
    use: (Connection) -> R...,
): R...
```

Opens a database file that no other connection can use until the callback ends. It is for a journal that must have one writer. It exists only on Unix. On Windows it raises an error.

With `nil` for `validate`, it creates a new file, which only the current user can read, and raises an error when the path exists. With a function for `validate`, it opens an existing file. `validate` first gets a `Reader` on a private copy. Raise an error there to refuse the file, which then stays unchanged. After that, `use` gets the connection.

Do not open the same file in another way during the callback. The journal mode of the file cannot be changed there.

Raises an error at once, without waiting, when another connection holds a lock on the file. `sqlite.failure` returns `nil` for that error. It also raises for `:memory:`, for a symbolic link, for a file with more than one hard link and when the file is moved or replaced during the callback.

Example (Unix only, because it raises an error on Windows; needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_owned_file(ctx, "journal.db", nil, function(db)
    db:execute("CREATE TABLE steps (name TEXT)")
    db:execute("INSERT INTO steps VALUES ('download')")
end)

local function validate(journal: sqlite.Reader)
    local tables = journal:query("SELECT name FROM sqlite_schema WHERE name = 'steps'")
    assert(#tables.rows == 1, "not a journal")
end
sqlite.with_owned_file(ctx, "journal.db", validate, function(db)
    db:execute("INSERT INTO steps VALUES ('install')")
    print(db:query("SELECT count(*) FROM steps").rows[1][1])
end)
```

Output:

```text
2
```

## sqlite.failure

```luau
sqlite.failure(ctx: Context, err: unknown): Failure?
```

Returns a `Failure` when `err`, a value caught by `pcall`, says that a lock stopped a call. Returns `nil` for every other error. Use it to decide whether to try again.

Repeat the whole `sqlite.with_open` or `transaction` call and not the single statement, because a failed transaction is undone.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

local function add(db: sqlite.Connection)
    db:execute("INSERT INTO visits VALUES ('ada')")
end

sqlite.with_open(ctx, "visits.db", function(db)
    db:execute("CREATE TABLE visits (name TEXT)")
    db:transaction(function()
        -- The transaction holds the write lock, so a second connection cannot write.
        local ok, err = pcall(function()
            sqlite.with_open(ctx, "visits.db", add, {busy_timeout = 0})
        end)
        local failure = sqlite.failure(ctx, err)
        print(ok, failure and failure.kind)
    end, {mode = "immediate"})
end)

local ok, err = pcall(function()
    sqlite.with_open(ctx, "missing/visits.db", add)
end)
print(ok, sqlite.failure(ctx, err))
```

Output:

```text
false	busy
false	nil
```

## Types

### type Null

The type of `sqlite.null` and of a `NULL` in a result.

Type name in a script: `sqlite.Null`.

- `read kind: "null"`: always `"null"`.

### type Integer

A whole number that a Luau number cannot hold exactly. `sqlite.integer` makes one for a parameter.

Type name in a script: `sqlite.Integer`.

- `read kind: "integer"`: always `"integer"`.
- `read decimal: string`: the number as decimal text.

### type Result

The rows from `query`. Rows and cells are arrays in the order of the SQL. `sqlite.records` gives the rows by column name.

Type name in a script: `sqlite.Result`.

- `columns: {string}`: the column names, in order. Two columns can have the same name. Without `AS`, a computed column has its expression as its name.
- `rows: {{Value}}`: one array of cells for each row. Every row has as many cells as `columns`, because `NULL` is a table and not `nil`.

### type Value

```luau
type Value = Null | Integer | string | number | buffer
```

A parameter or a result cell. Booleans, `nil`, `nan`, infinite numbers and text that is not UTF-8 are not accepted as parameters. A result can hold an infinite number, but text that is not UTF-8 raises an error. Read such text with `CAST(column AS BLOB)`.

Type name in a script: `sqlite.Value`.

### type Connection

An open database, passed to the callback of `with_open`, `with_snapshot` and `with_owned_file`.

Type name in a script: `sqlite.Connection`.

It also has every member of `Statements`.

- `read Connection:transaction<R...>(callback: (Transaction) -> R..., options: TransactionOptions?): R...`: runs `callback` with a `Transaction` and returns what the callback returns. The changes are saved together when it returns, and undone together when it raises an error. The error then continues to the caller. An error that you catch inside the callback does not undo earlier changes. Inside the callback, use the transaction and not the connection, which raises an error, also in a coroutine or another task. A transaction cannot be nested in one on the same connection. A transaction on another connection can run inside: each one is saved or undone on its own, so an outer transaction that fails later does not undo an inner one that has ended. Use two different files, because on one file the inner transaction can wait for the lock of the outer one until `busy_timeout` ends. By default the transaction takes its write lock at the first change. `options` can make it take the lock at the start.
- `read Connection:user_version(): number`: returns the schema version of the file, a whole number that SQLite stores and does not use itself. A new file has `0`.
- `read Connection:journal_mode(): string`: returns the journal mode of the file, such as `"delete"` or `"wal"`. A database in memory gives `"memory"`.
- `read Connection:set_journal_mode(mode: "delete" | "wal"): ()`: sets the journal mode to `"delete"` or `"wal"`. In `"wal"` mode others can read while one connection writes. The file keeps the mode, so set it once, right after you create the file. Raises inside a transaction, for a database in memory and in the callback of `with_owned_file`. When another connection holds a lock, it can raise `database is locked` without waiting.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

local function migrate(tx: sqlite.Transaction): number
    local version = tx:user_version()
    assert(version <= 2, "a newer program wrote this file")
    if version < 1 then
        tx:execute("CREATE TABLE notes (text TEXT)")
    end
    if version < 2 then
        tx:execute("ALTER TABLE notes ADD COLUMN created TEXT")
    end
    tx:set_user_version(2)
    return version
end

for _ = 1, 2 do
    sqlite.with_open(ctx, "notes.db", function(db)
        db:set_journal_mode("wal")
        local before = db:transaction(migrate, {mode = "immediate"})
        print(before, db:user_version(), db:journal_mode())
    end)
end
```

Output:

```text
0	2	wal
2	2	wal
```

### type OpenOptions

Options for `sqlite.with_open` and `sqlite.with_read_only`. An unknown key raises an error. `fino check` refuses a plain `{}` here in strict mode, so leave out empty options or write `local options: sqlite.OpenOptions = {}` first. Do the same for a table with both options, because the checker can miss a wrong value in a table that is written in the call.

Type name in a script: `sqlite.OpenOptions`.

- `read busy_timeout: number?`: how long a statement waits for a lock that another connection holds, in seconds, with a fraction if you need one. `0` does not wait. Default 5.
- `read synchronous: ("normal" | "full")?`: how often SQLite waits until the disk has the data. Default `"full"`. `"normal"` waits less often. Use it with the journal mode `"wal"`: the file stays consistent, but a power loss or a crash of the system can undo the last commits. A crash of the script alone loses no commit. In the journal mode `"delete"`, a power loss can in rare cases damage the file. The setting belongs to the connection, so pass it each time.

### type Statements

The functions that a connection and a transaction share. A function that takes `sqlite.Statements` works with both.

Parameters replace the `?` marks in the SQL, in order. Always pass data this way and not as part of the SQL text. `?1` uses the first parameter and can appear several times. A name such as `:id` also works, but its value still comes from the position: the first name in the statement takes the first parameter. The number of parameters must match exactly.

Type name in a script: `sqlite.Statements`.

- `read Statements:execute(sql: string, parameters: {Value}?): number`: runs one statement that returns no rows and returns the number of rows it inserted, updated or deleted. That number does not include rows changed by triggers or foreign keys, or rows that `REPLACE` removes. An updated row counts also when its values stay the same. A statement that changes no rows, such as `CREATE TABLE`, returns `0`. Raises for a statement that returns rows, for a broken constraint and for any SQL error.
- `read Statements:query(sql: string, parameters: {Value}?): Result`: runs one statement that returns rows, and returns all of them in memory. When nothing matches, `rows` is empty and `columns` is still filled. Add a `LIMIT` when the table may be large. The statement can be an `INSERT`, `UPDATE` or `DELETE` with `RETURNING`, for example to get the id of a new row. SQLite returns those rows in no fixed order. Such a statement takes effect as a whole: when it fails, when a deadline ends it or when a row cannot be read, all of its changes are undone and `query` raises an error. Use `sqlite.with_read_only` for SQL that must not change data. `EXPLAIN` and `EXPLAIN QUERY PLAN` work before `SELECT`, `INSERT`, `UPDATE` and `DELETE`, also without `RETURNING`, and change nothing. Before a statement that every connection refuses, such as `PRAGMA`, `ATTACH` or `BEGIN`, they raise an error too. Raises for a write without `RETURNING` and for any SQL error.

Example (needs a build with the `sqlite` feature):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_open(ctx, ":memory:", function(db)
    db:execute("CREATE TABLE tasks (id INTEGER PRIMARY KEY, title TEXT)")
    local added = db:query("INSERT INTO tasks (title) VALUES (?) RETURNING id", {"write docs"})
    print("added", added.rows[1][1])
    local removed = db:query("DELETE FROM tasks RETURNING id, title")
    print("removed", removed.rows[1][1], removed.rows[1][2])
end)
```

Output:

```text
added	1
removed	1	write docs
```

### type Transaction

A running transaction. It stops working when its callback ends.

Type name in a script: `sqlite.Transaction`.

It also has every member of `Statements`.

- `read Transaction:execute_many(sql: string, rows: {{Value}}): number`: runs one statement once for each array of parameters in `rows`, and returns the total number of changed rows. Unlike `execute`, the total includes rows changed by triggers and foreign keys, and those in the internal tables of a full-text or R*Tree table. An empty `rows` changes nothing and returns `0`. When one row fails, it raises an error. Let the error leave the callback to undo the earlier rows too.
- `read Transaction:user_version(): number`: returns the schema version, as `Connection.user_version` does.
- `read Transaction:set_user_version(version: number): ()`: sets the schema version to a whole number from -2147483648 to 2147483647. It is saved or undone with the rest of the transaction.

### type TransactionOptions

Options for `Connection.transaction`. An unknown key raises an error.

Type name in a script: `sqlite.TransactionOptions`.

- `read mode: ("deferred" | "immediate")?`: `"immediate"` takes the write lock at the start and waits for it up to `busy_timeout`. Use it for a transaction that reads and then writes. `"deferred"` takes the lock at the first change. After a read, that change can fail at once with `database is locked`, whatever the timeout. Default `"deferred"`.

### type Reader

A connection that can only read, from `with_read_only` and the `validate` callback of `with_owned_file`.

Type name in a script: `sqlite.Reader`.

- `read Reader:query(sql: string, parameters: {Value}?): Result`: works as `Statements.query` does, but raises for every statement that changes data, also with `RETURNING` or after `EXPLAIN`.
- `read Reader:user_version(): number`: returns the schema version, as `Connection.user_version` does.
- `read Reader:journal_mode(): string`: returns the journal mode, as `Connection.journal_mode` does.

### type Failure

What `sqlite.failure` returns.

Type name in a script: `sqlite.Failure`.

- `read kind: "busy" | "locked"`: `"busy"` when another connection holds the lock. The wait ran out, or SQLite did not wait. Trying again can help. `"locked"` for a conflict inside one connection or a shared cache, where waiting does not help.
- `read message: string`: the message from SQLite.

## Short type names

The signatures on this page write these types out in full.

- `sqlite.Parameters` = `{Value}`
- `sqlite.Record` = `{[string]: Value}`
- `sqlite.JournalMode` = `"delete" | "wal"`

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `Context`: `ctx.sqlite.with_open`, `ctx.sqlite.with_snapshot`, `ctx.sqlite.with_read_only`, `ctx.sqlite.with_owned_file`, `ctx.sqlite.failure`
