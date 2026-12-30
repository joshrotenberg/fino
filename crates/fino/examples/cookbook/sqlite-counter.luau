--!strict
-- fino: script
-- Keep state between runs: count how often each name has been seen.
-- The file carries a schema version, so the script can migrate it later.
-- Usage: fino sqlite-counter.luau DATABASE NAME
local host = require("@fino/host")
local io = require("@fino/io")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)

local usage = "usage: sqlite-counter.luau DATABASE NAME"
local database, name = assert(argv[1], usage), assert(argv[2], usage)

-- The schema version this script writes. A file starts at 0.
local SCHEMA = 2

local visits = sqlite.with_open(ctx, database, function(db)
    db:execute("CREATE TABLE IF NOT EXISTS visits (name TEXT PRIMARY KEY, count INTEGER NOT NULL)")
    -- Migrate in one transaction: the tables and the version change together or not at all.
    db:transaction(function(tx)
        -- Write before reading the version. The write takes the write lock and waits for another
        -- run that holds it. A transaction that reads first fails at once when it then has to write.
        tx:execute("DELETE FROM visits WHERE 0")
        local version = tx:user_version()
        assert(version <= SCHEMA, `{database} has schema version {version}, newer than this script`)
        if version < 2 then
            tx:execute("CREATE TABLE runs (at TEXT NOT NULL)")
        end
        if version < SCHEMA then
            tx:set_user_version(SCHEMA)
        end
    end)
    -- One transaction, so the count read back is the one this run wrote.
    -- "immediate" takes the write lock first, waiting if another process holds it.
    return db:transaction(function(tx)
        tx:execute("INSERT INTO runs VALUES (datetime('now'))")
        tx:execute("INSERT INTO visits VALUES (?1, 1) ON CONFLICT (name) DO UPDATE SET count = count + 1", {name})
        return tx:query("SELECT count FROM visits WHERE name = ?1", {name}).rows[1][1]
    end, {mode = "immediate"})
end)
io.write_line(ctx, string.format("%s: %s", name, tostring(visits)))
