--!strict
-- fino: script
-- Turn a CSV file with a header into a JSON array of objects.
-- CSV has no types, so every value is text.
-- Exits with 1 when FILE cannot be read or converted, and 2 for wrong usage.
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
local read, source = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local parsed, rows = pcall(csv.decode, source)
if not parsed then process.exit(ctx, 1, `{file}: {string.match(tostring(rows), "[^\n]+")}`) end
local header = table.remove(rows, 1) or process.exit(ctx, 1, `{file}: no header row`)
for index, column in header do
    if table.find(header, column) ~= index then
        process.exit(ctx, 1, `{file}: the header has the column "{column}" twice`)
    end
end

local records = json.array({} :: {{[string]: string}})
for index, row in rows do
    if #row ~= #header then
        process.exit(ctx, 1, `{file}: row {index + 1} has {#row} fields, the header has {#header}`)
    end
    local record: {[string]: string} = {}
    for position, column in header do
        record[column] = row[position]
    end
    table.insert(records, record)
end
local ok, text = pcall(json.encode, records)
if not ok then
    process.exit(ctx, 1, `{file}: {string.match(tostring(text), "[^\n]+")}`)
end
io.write_line(ctx, text)
