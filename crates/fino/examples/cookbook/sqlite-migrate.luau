--!strict
-- fino: script
-- Apply numbered .sql files to a SQLite database, each one once and in order.
-- Files are named like 001-create-users.sql. A failed file changes nothing.
-- End each statement with a semicolon at the end of a line.
-- Usage: fino sqlite-migrate.luau DATABASE DIRECTORY
-- Replaces: `for f in migrations/*.sql; do sqlite3 app.db < "$f"; done` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)

local usage = "usage: sqlite-migrate.luau DATABASE DIRECTORY"
local database, directory = assert(argv[1], usage), assert(argv[2], usage)
local versions: {number}, names: {[number]: string} = {}, {}
for _, entry in fs.list(ctx, directory) do
    if string.find(entry.name, "%.sql$") then
        local version = tonumber(string.match(entry.name, "^%d+")) or error(`{entry.name} does not start with a number`)
        assert(names[version] == nil, `{names[version]} and {entry.name} have the same number`)
        names[version] = entry.name
        table.insert(versions, version)
    end
end
table.sort(versions)

local function run(tx: sqlite.Transaction, name: string)
    local statement, start = "", 1
    local lines = fs.read_lines(ctx, path.join(ctx, directory, name))
    for number, line in lines do
        statement ..= line .. "\n"
        -- The statements inside a trigger end in semicolons too.
        local trigger = string.find(string.upper(statement), "CREATE%s+[TEMPORARY]*%s*TRIGGER%s")
        local ending = if trigger then "END%s*;%s*$" else ";%s*$"
        if number == #lines or string.find(string.upper(line), ending) then
            -- What is left after the last statement can be only comments.
            local blank = string.find(string.gsub(statement, "%-%-[^\n]*", ""), "%S") == nil
            local ok, message = pcall(function() return blank or tx:execute(statement) end)
            assert(ok, `{name}, statement at line {start}: {message}`)
            statement, start = "", number + 1
        end
    end
end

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
