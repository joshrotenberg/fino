--!strict
-- fino: script
-- Keep state between runs: count how often each name has been seen.
-- Usage: fino sqlite-counter.luau DATABASE NAME
-- Replaces: `sqlite3 visits.db "INSERT ... ON CONFLICT DO UPDATE ..."` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)

local usage = "usage: sqlite-counter.luau DATABASE NAME"
local database, name = assert(argv[1], usage), assert(argv[2], usage)

local visits = sqlite.with_open(ctx, database, function(db)
    db:execute("CREATE TABLE IF NOT EXISTS visits (name TEXT PRIMARY KEY, count INTEGER NOT NULL)")
    -- One transaction, so the count read back is the one this run wrote.
    -- "immediate" takes the write lock first, waiting if another process holds it.
    return db:transaction(function(tx)
        tx:execute("INSERT INTO visits VALUES (?1, 1) ON CONFLICT (name) DO UPDATE SET count = count + 1", {name})
        return tx:query("SELECT count FROM visits WHERE name = ?1", {name}).rows[1][1]
    end, {mode = "immediate"})
end)
io.write_line(ctx, string.format("%s: %s", name, tostring(visits)))
