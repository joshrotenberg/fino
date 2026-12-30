--!strict
-- fino: script
-- Run a query on a SQLite database and print the rows as an aligned table.
-- Each extra argument fills one ? in the query. The database is opened read-only.
-- Usage: fino sqlite-query.luau DATABASE SQL [VALUE ...]
-- Replaces: `sqlite3 -header -column shop.db 'SELECT * FROM items'` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)

local usage = "usage: sqlite-query.luau DATABASE SQL [VALUE ...]"
local database, sql = assert(argv[1], usage), assert(argv[2], usage)
local values: {sqlite.Value} = {}
for index = 3, #argv do
    table.insert(values, argv[index])
end

local function show(cell: sqlite.Value): string
    if type(cell) == "table" then
        return if cell.kind == "null" then "NULL" else cell.decimal
    elseif type(cell) == "buffer" then
        return `<{buffer.len(cell)} bytes>`
    end
    -- A line break inside a cell would break the table.
    return (string.gsub(tostring(cell), "%s", " "))
end

local result = sqlite.with_read_only(ctx, database, function(db)
    return db:query(sql, values)
end)

local lines: {{string}} = {result.columns, {}}
for _, row in result.rows do
    local line: {string} = {}
    for _, cell in row do
        table.insert(line, show(cell))
    end
    table.insert(lines, line)
end
for column in result.columns do
    local width = 0
    for _, line in lines do
        width = math.max(width, utf8.len(line[column] or "") or 0)
    end
    lines[2][column] = string.rep("-", width)
    for _, line in lines do
        line[column] ..= string.rep(" ", width - (utf8.len(line[column]) or 0))
    end
end
for _, line in lines do
    io.write_line(ctx, (string.gsub(table.concat(line, "  "), " +$", "")))
end
