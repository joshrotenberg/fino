--!strict
-- fino: script
-- Load a CSV file with a header into a new SQLite table.
-- Exits with 1 when the rows cannot be read or saved, and 2 for wrong usage.
-- Usage: fino csv-to-sqlite.luau CSV DATABASE TABLE
-- Replaces: `sqlite3 shop.db '.import --csv items.csv items'` (shell)
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)

if #argv ~= 3 then
    process.exit(ctx, 2, "usage: csv-to-sqlite.luau CSV DATABASE TABLE")
end
local file, database, name = argv[1], argv[2], argv[3]

local read, text = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local parsed, rows = pcall(csv.decode, text)
if not parsed then process.exit(ctx, 1, `{file}: {string.match(tostring(rows), "[^\n]+")}`) end
local header = table.remove(rows, 1) or process.exit(ctx, 1, `{file} has no header row`)

-- SQL parameters cannot stand for names, so quote them.
local function quote(identifier: string): string
    return '"' .. string.gsub(identifier, '"', '""') .. '"'
end
local columns: {string}, marks: {string} = {}, {}
for index, column in header do
    columns[index] = quote(column)
    marks[index] = "?" .. index
end
local values: {sqlite.Parameters} = {}
for index, row in rows do
    if #row ~= #header then
        process.exit(ctx, 1, `{file}: row {index + 1} has {#row} fields, the header has {#header}`)
    end
    table.insert(values, table.clone(row) :: {any})
end

local saved, problem = pcall(function(): string
    sqlite.with_open(ctx, database, function(db)
        db:transaction(function(tx)
            tx:execute(`CREATE TABLE {quote(name)} ({table.concat(columns, ", ")})`)
            tx:execute_many(`INSERT INTO {quote(name)} VALUES ({table.concat(marks, ", ")})`, values)
        end)
    end)
    return ""
end)
if not saved then process.exit(ctx, 1, `{database}: {string.match(tostring(problem), "[^\n]+")}`) end
io.write_line(ctx, `{name}: {#rows} rows`)
