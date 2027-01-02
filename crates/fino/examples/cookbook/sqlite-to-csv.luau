--!strict
-- fino: script
-- Print a SQLite table as CSV with a header. NULL becomes an empty field.
-- Cells are written as they are. A spreadsheet runs a cell that starts with = as a formula.
-- Exits with 1 when the table cannot be read or written as CSV, and 2 for wrong usage.
-- Usage: fino sqlite-to-csv.luau DATABASE TABLE > table.csv
-- Replaces: `sqlite3 -header -csv shop.db 'SELECT * FROM items' > items.csv` (shell)
local csv = require("@fino/csv")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)

local usage = "usage: sqlite-to-csv.luau DATABASE TABLE"
if #argv < 2 then process.exit(ctx, 2, usage) end
local database, name = argv[1], argv[2]

local queried, result = pcall(function()
    return sqlite.with_read_only(ctx, database, function(db)
        -- A SQL parameter cannot stand for a table name, so quote it.
        return db:query('SELECT * FROM "' .. string.gsub(name, '"', '""') .. '"')
    end)
end)
if not queried then process.exit(ctx, 1, `{string.match(tostring(result), "[^\n]+")}`) end

local rows: {{string}} = {result.columns}
for index, row in result.rows do
    local fields: {string} = {}
    for column, cell in row do
        if type(cell) == "table" then
            table.insert(fields, if cell.kind == "null" then "" else cell.decimal)
        elseif type(cell) == "buffer" then
            process.exit(ctx, 1, `row {index}, column {result.columns[column]}: binary data does not fit in CSV`)
        else
            table.insert(fields, tostring(cell))
        end
    end
    table.insert(rows, fields)
end
io.write(ctx, csv.encode(rows))
