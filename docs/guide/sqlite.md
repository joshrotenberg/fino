# SQLite

`@fino/sqlite` keeps data in an SQLite database file. It needs a Fino built with the `sqlite` feature, as in the [install steps](install.md).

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
print(table.concat(open.columns, ", "))
for _, row in open.rows do
    print(row[1], row[2])
end
```

<!-- sample: output -->

```text
1 changed
id, title
1	write docs
3	call Ada
```

- `execute` runs a statement that changes data and returns the number of changed rows. `query` returns `columns` and `rows`, and each row is an array of values.
- Pass values as parameters, with a `?` for each. Do not join them into the SQL text.
- One call runs one statement.
- SQLite has no boolean type. Store `1` and `0`.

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
