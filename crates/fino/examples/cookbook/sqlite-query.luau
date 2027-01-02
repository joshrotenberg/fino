--!strict
-- fino: script
-- Run a query on a SQLite database and print the rows as an aligned table.
-- Each VALUE fills one ? as text. When a number would give other rows, the script stops. It changes no data.
-- Exits with 1 when the database cannot answer the query, and 2 for wrong usage.
-- Usage: fino sqlite-query.luau DATABASE SQL [VALUE ...]
-- Replaces: `sqlite3 -header -column shop.db 'SELECT * FROM items'` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)
local usage = "usage: sqlite-query.luau DATABASE SQL [VALUE ...]"
if #argv < 2 then process.exit(ctx, 2, usage) end
local database, sql = argv[1], argv[2]

local function show(cell: sqlite.Value): string
    if type(cell) == "table" then
        return if cell.kind == "null" then "NULL" else cell.decimal
    elseif type(cell) == "buffer" then
        return `<{buffer.len(cell)} bytes>`
    end
    -- A line break would break the table, and a terminal acts on control characters.
    return (string.gsub(tostring(cell), "[%s%c]", " "))
end

local function run(values: {sqlite.Value}): string
    local result = sqlite.with_read_only(ctx, database, function(db) return db:query(sql, values) end)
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
    local output: {string} = {}
    for _, line in lines do
        table.insert(output, (string.gsub(table.concat(line, "  "), " +$", "")))
    end
    return table.concat(output, "\n")
end
local values: {sqlite.Value}, numeric = {}, false
for index = 3, #argv do
    local number = if string.find(argv[index], "^%-?[%d.]+$") then tonumber(argv[index]) else nil
    table.insert(values, number or argv[index])
    numeric = numeric or number ~= nil
end
local ran, output = pcall(run, table.move(argv, 3, #argv, 1, {}) :: {any})
if not ran then process.exit(ctx, 1, `{string.match(tostring(output), "[^\n]+")}`) end
-- SQLite sorts every number below every text, so `count(*) >= ?` is never true for a text.
if numeric then
    local again, other = pcall(run, values)
    if not again then process.exit(ctx, 1, `{string.match(tostring(other), "[^\n]+")}`) end
    if other ~= output then
        process.exit(ctx, 1, "the rows depend on the type of a VALUE: write CAST(? AS NUMERIC) or CAST(? AS TEXT) in the query")
    end
end
io.write_line(ctx, output)
