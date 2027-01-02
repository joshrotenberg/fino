--!strict
-- fino: script
-- Turn a JSON array of objects into CSV with the columns you name.
-- A null or missing value gives an empty cell.
-- Exits with 1 when FILE cannot be read or converted, and 2 for wrong usage.
-- Usage: fino json-to-csv.luau FILE COLUMN [COLUMN ...]
-- Replaces: `jq -r '["name","price"], (.[] | [.name, .price]) | @csv' items.json` (shell)
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local file = argv[1]
local columns = table.move(argv, 2, #argv, 1, {} :: {string})
if #columns == 0 then
    process.exit(ctx, 2, "usage: json-to-csv.luau FILE COLUMN [COLUMN ...]")
end

-- Some Windows editors start a file with a byte order mark, which json.decode refuses.
local read, text = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local ok, records = pcall(json.decode, (string.gsub(text, "^\xEF\xBB\xBF", "")))
if not ok then
    process.exit(ctx, 1, `{file}: {string.match(tostring(records), "[^\n]+")}`)
elseif not json.is_array(records) then
    process.exit(ctx, 1, `{file}: the document must be a JSON array`)
end

local rows = {columns}
local seen: {[string]: boolean} = {}
for index, record in records :: {unknown} do
    if type(record) ~= "table" or json.is_array(record) then
        process.exit(ctx, 1, `{file}: item {index} is not a JSON object`)
    end
    local row: {string} = {}
    for _, column in columns do
        local value = (record :: {[string]: unknown})[column]
        if type(value) == "table" then
            process.exit(ctx, 1, `{file}: item {index}: {column} is a list or object and does not fit in a cell`)
        end
        seen[column] = seen[column] or value ~= nil
        local empty = value == nil or value == json.null
        table.insert(row, if empty then "" elseif type(value) == "string" then value else json.encode(value))
    end
    table.insert(rows, row)
end
for _, column in columns do
    -- A name that no item has is a typing mistake, not a column of empty cells.
    if #rows > 1 and not seen[column] then
        process.exit(ctx, 1, `{file}: no item has the key {column}`)
    end
end
io.write(ctx, csv.encode(rows))
