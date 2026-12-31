# SQLite

`@fino/sqlite` keeps data in an SQLite database file. It is part of a default build of Fino.

Every function, option and limit: [`sqlite`](../reference/sqlite.md) in the module reference.

## Store and read rows

`sqlite.with_open` opens the file, or creates it, and calls your function with the connection. It closes the database afterwards and returns what your function returns.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_open(ctx, "tasks.db", function(db)
    db:execute([[
        CREATE TABLE IF NOT EXISTS tasks (
            id INTEGER PRIMARY KEY,
            title TEXT NOT NULL,
            done INTEGER NOT NULL DEFAULT 0
        )
    ]])
    for _, title in {"write docs", "buy tea", "call Ada"} do
        db:execute("INSERT INTO tasks (title) VALUES (?)", {title})
    end
    local changed = db:execute("UPDATE tasks SET done = 1 WHERE title = ?", {"buy tea"})
    print(changed .. " changed")
end)

local open = sqlite.with_open(ctx, "tasks.db", function(db)
    return db:query("SELECT id, title FROM tasks WHERE done = ? ORDER BY id", {0})
end)
for _, task in sqlite.records(open) do
    print(task.id, task.title)
end
```

<!-- sample: output -->

```text
1 changed
1	write docs
3	call Ada
```

- `execute` runs a statement that changes data and returns the number of changed rows. `query` returns `columns` and `rows`, and each row is an array of values. `sqlite.records` gives each row as a table by column name.
- To get the id of a new row, add `RETURNING id` to the `INSERT` and run it with `query`: `db:query("INSERT INTO tasks (title) VALUES (?) RETURNING id", {title}).rows[1][1]`.
- Pass values as parameters, with a `?` for each. Do not join them into the SQL text.
- One call runs one statement.
- SQLite has no boolean type. Store `1` and `0`.

## Use the values of a row

A cell can be a string, a number, a buffer or `NULL`, and `fino check` does not know which. `sqlite.text` and `sqlite.number` return the value with its type, and `nil` for `NULL`. They raise an error for a value of another type.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_open(ctx, ":memory:", function(db)
    db:execute("CREATE TABLE items (name TEXT NOT NULL, price REAL, note TEXT)")
    db:execute("INSERT INTO items VALUES ('tea', 2.5, NULL), ('mug', NULL, 'sold out')")
    local total = 0
    for _, item in sqlite.records(db:query("SELECT * FROM items")) do
        total += sqlite.number(item.price) or 0
        local name = assert(sqlite.text(item.name))
        print(string.upper(name), sqlite.text(item.note) or "-")
    end
    print("total", total)
end)
```

<!-- sample: output -->

```text
TEA	-
MUG	sold out
total	2.5
```

`NULL` in a result is a table, so `if item.note then` runs for it. Test with `sqlite.is_null(item.note)`. `sqlite.number` raises an error for an integer beyond plus or minus 9007199254740991, which a number cannot hold exactly.

## Give callback options a type

`sqlite.with_open` and `sqlite.with_read_only` use a generic type pack to preserve every value returned by the callback. Luau's checker can reject an options literal that omits an optional field when you pass it directly to a function with a generic type pack. Assign the literal to a local variable annotated with the options record type, then pass that variable. In SQLite, use `sqlite.OpenOptions`. This checks the option names and values and lets you leave out fields you do not need. [Checker limit #302](https://github.com/joshrotenberg/fino/issues/302)

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

local options: sqlite.OpenOptions = {busy_timeout = 0}

local write_version: number, write_label: string = sqlite.with_open(ctx, "options.db", function(db)
    db:execute("CREATE TABLE IF NOT EXISTS items (name TEXT)")
    return db:user_version(), "writer"
end, options)

local read_version: number, read_label: string = sqlite.with_read_only(ctx, "options.db", function(db)
    return db:user_version(), "reader"
end, options)

print(write_label, write_version)
print(read_label, read_version)
```

<!-- sample: output -->

```text
writer	0
reader	0
```

## Change several things together

A transaction saves all of its changes or none. An error inside it undoes them.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

sqlite.with_open(ctx, "bank.db", function(db)
    db:execute("CREATE TABLE accounts (name TEXT PRIMARY KEY, balance INTEGER CHECK (balance >= 0))")
    db:execute("INSERT INTO accounts VALUES ('ada', 10), ('grace', 0)")

    local function move(amount: number)
        db:transaction(function(tx)
            tx:execute("UPDATE accounts SET balance = balance + ? WHERE name = 'grace'", {amount})
            tx:execute("UPDATE accounts SET balance = balance - ? WHERE name = 'ada'", {amount})
        end)
    end

    move(4)
    print((pcall(move, 100)))
    for _, row in db:query("SELECT name, balance FROM accounts ORDER BY name").rows do
        print(row[1], row[2])
    end
end)
```

<!-- sample: output -->

```text
false
ada	6
grace	4
```

Use `:memory:` as the path for a database that is gone when the function ends. [SQLite in detail](../sqlite.md) covers locks, `NULL`, large integers, snapshots and read-only access.
