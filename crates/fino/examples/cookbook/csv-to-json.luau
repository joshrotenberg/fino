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
local ctx, argv = host.arguments(...)

local file = argv[1] or error("usage: csv-to-json.luau FILE", 0)
local rows = csv.decode(fs.read(ctx, file))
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
io.write_line(ctx, json.encode(records))
