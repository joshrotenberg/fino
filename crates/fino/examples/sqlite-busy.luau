--!strict
-- fino: script
-- Share a database file with other processes: wait for a held lock, take the
-- write lock before reading, and retry when the lock stays busy.
-- Usage: fino sqlite-busy.luau DATABASE NAME [BUSY_TIMEOUT_SECONDS] [deferred]
local host = require("@fino/host")
local io = require("@fino/io")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)

local usage = "usage: sqlite-busy.luau DATABASE NAME [BUSY_TIMEOUT_SECONDS] [deferred]"
local database, name = assert(argv[1], usage), assert(argv[2], usage)
local options: sqlite.OpenOptions = {busy_timeout = if argv[3] then assert(tonumber(argv[3]), usage) else nil}
local mode: sqlite.TransactionOptions = {mode = if argv[4] == "deferred" then "deferred" else "immediate"}

-- Read the count, then write it back. A deferred transaction fails at once on
-- the second step when another connection holds the write lock.
local function visit(db: sqlite.Connection): (number, string)
    db:execute("CREATE TABLE IF NOT EXISTS visits (name TEXT PRIMARY KEY, count INTEGER NOT NULL)")
    return db:transaction(function(tx): (number, string)
        local found = tx:query("SELECT count FROM visits WHERE name = ?1", {name}).rows[1]
        local previous = if found then found[1] else 0
        assert(type(previous) == "number", "count is not a number")
        local count = previous + 1
        tx:execute("INSERT INTO visits VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET count = ?2", {name, count})
        return count, name
    end, mode)
end

local attempts = 0
while true do
    attempts += 1
    local ok, count, who = pcall(sqlite.with_open, ctx, database, visit, options)
    if ok then
        io.write_line(ctx, string.format("%s: %d", who, count))
        break
    end
    local failure = sqlite.failure(ctx, count)
    if not (failure and failure.kind == "busy") or attempts == 3 then
        error(count, 0)
    end
    io.write_line(ctx, "busy, retrying")
end
