--!strict
-- fino: script
-- Apply numbered .sql files to a SQLite database, each one once and in order.
-- Files are named like 001-create-users.sql. Each one runs in a transaction, so it cannot hold BEGIN, PRAGMA or SELECT.
-- Exits with 1 when a migration cannot be applied, and 2 for wrong usage.
-- Usage: fino sqlite-migrate.luau DATABASE DIRECTORY
-- Replaces: `for f in migrations/*.sql; do sqlite3 app.db < "$f"; done` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)
local usage = "usage: sqlite-migrate.luau DATABASE DIRECTORY"
if #argv < 2 then process.exit(ctx, 2, usage) end
local database, directory = argv[1], argv[2]
local versions: {number}, names: {[number]: string} = {}, {}
local listed, entries = pcall(fs.list, ctx, directory)
if not listed then process.exit(ctx, 1, `cannot list {directory}`) end
for _, entry in entries do
    if string.find(entry.name, "%.sql$") then
        local version = tonumber(string.match(entry.name, "^%d+")) or process.exit(ctx, 1, `{entry.name} does not start with a number`)
        if names[version] ~= nil then
            process.exit(ctx, 1, `{names[version]} and {entry.name} have the same number`)
        end
        names[version] = entry.name
        table.insert(versions, version)
    end
end
table.sort(versions)
-- One call to Fino takes one statement. A semicolon ends one, but not inside these.
local CLOSE = {["--"] = "\n", ["/*"] = "*/", ["'"] = "'", ['"'] = '"', ["`"] = "`", ["["] = "]"}
local function run(tx: sqlite.Transaction, name: string)
    local sql = fs.read(ctx, path.join(ctx, directory, name)) .. "\n;"
    local at, start = 1, 1
    while at <= #sql do
        local open = string.match(sql, "^%-%-", at) or string.match(sql, "^/%*", at) or string.sub(sql, at, at)
        local _, last = string.find(sql, CLOSE[open] or "", at + #open, true)
        at = (last or error(`{name}: {open} is not closed`, 0)) + 1
        if open == ";" then
            local ok, message = pcall(function() return tx:execute(string.sub(sql, start, at - 1)) end)
            local problem = string.split(tostring(message), "\n")[1]
            if ok or problem == "SQL is empty or comment only" then
                start = at
            elseif problem ~= "incomplete input" or at > #sql then -- a trigger has semicolons inside
                local line = #string.split(string.sub(sql, 1, (string.find(sql, "%S", start))), "\n")
                error(`{name}, statement at line {line}: {message}`, 0)
            end
        end
    end
end
local migrated, problem = pcall(function(): string
    sqlite.with_open(ctx, database, function(db)
        db:execute("CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        local applied = 0
        for _, version in versions do
            if #db:query("SELECT 1 FROM schema_migrations WHERE version = ?", {version}).rows == 0 then
                db:transaction(function(tx)
                    run(tx, names[version])
                    tx:execute("INSERT INTO schema_migrations VALUES (?, ?)", {version, names[version]})
                end)
                io.write_line(ctx, `applied {names[version]}`)
                applied += 1
            end
        end
        io.write_line(ctx, `{applied} applied, {#versions - applied} already there`)
    end)
    return ""
end)
if not migrated then
    if string.find(tostring(problem), "stdout: ", 1, true) then error(problem, 0) end -- a closed pipe
    process.exit(ctx, 1, `{string.match(tostring(problem), "[^\n]+")}`)
end
