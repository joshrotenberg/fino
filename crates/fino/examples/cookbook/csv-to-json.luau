--!strict
-- fino: script
-- Turn a CSV file with a header into a JSON array of objects.
-- CSV has no types, so every value is text.
-- Usage: fino csv-to-json.luau FILE
-- Replaces: `python3 -c 'import csv,json,sys; print(json.dumps(list(csv.DictReader(sys.stdin))))' < items.csv` (Python)
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv ~= 1 then process.exit(ctx, 2, "usage: csv-to-json.luau FILE") end
local file = argv[1]
-- Reads the rows, and fails when a quoted field is never closed and swallows the rest of the file.
local function read_rows(file: string): {{string}}
    local rows = csv.decode(fs.read(ctx, file) .. "\nEND\n")
    if table.concat(table.remove(rows) or {}) ~= "END" then
        error(`{file}: a quote opened in row {#rows + 1} is never closed`, 0)
    end
    return rows
end
local rows = read_rows(file)
local header = table.remove(rows, 1) or error(`{file}: no header row`, 0)
for index, column in header do
    if table.find(header, column) ~= index then
        error(`{file}: the header has the column "{column}" twice`, 0)
    end
end

local records = json.array({} :: {{[string]: string}})
for index, row in rows do
    if #row ~= #header then
        error(`{file}: row {index + 1} has {#row} fields, the header has {#header}`, 0)
    end
    local record: {[string]: string} = {}
    for position, column in header do
        record[column] = row[position]
    end
    table.insert(records, record)
end
local ok, text = pcall(json.encode, records)
if not ok then
    error(`{file}: {string.match(tostring(text), "[^\n]+")}`, 0)
end
io.write_line(ctx, text)
