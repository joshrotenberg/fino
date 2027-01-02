--!strict
-- fino: script
-- Join two CSV files on a key column that both have.
-- Rows without a partner in the other file are left out. The counts for LEFT go to stderr.
-- Exits with 1 when a file cannot be read or joined, and 2 for wrong usage.
-- Usage: fino csv-join.luau LEFT RIGHT KEY
-- Replaces: `join -t, -1 2 -2 1 <(tail -n +2 orders.csv | sort -t, -k2,2) <(tail -n +2 customers.csv | sort -t, -k1,1)` (Bash)
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv ~= 3 then process.exit(ctx, 2, "usage: csv-join.luau LEFT RIGHT KEY") end
local leftFile, rightFile, key = argv[1], argv[2], argv[3]

local function load(file: string): ({string}, {{string}}, number)
    local read, text = pcall(fs.read, ctx, file)
    if not read then process.exit(ctx, 1, `cannot read {file}`) end
    local ok, rows = pcall(csv.decode, text)
    if not ok then
        process.exit(ctx, 1, `{file}: {string.match(tostring(rows), "[^\n]+")}`)
    end
    local header = table.remove(rows, 1) or process.exit(ctx, 1, `{file}: no header row`)
    for index, row in rows do
        if #row ~= #header then
            process.exit(ctx, 1, `{file}: row {index + 1} has {#row} fields, the header has {#header}`)
        end
    end
    return header, rows, table.find(header, key) or process.exit(ctx, 1, `{file}: no column named {key}`)
end
local leftHeader, leftRows, leftKey = load(leftFile)
local rightHeader, rightRows, rightKey = load(rightFile)

local header = table.clone(leftHeader)
table.remove(rightHeader, rightKey)
for _, column in rightHeader do
    local name = if table.find(leftHeader, column) then `{column}_right` else column
    if table.find(header, name) then
        process.exit(ctx, 1, `the result would have the column "{name}" twice: rename one of them`)
    end
    table.insert(header, name)
end

local partners: {[string]: {{string}}} = {}
for _, row in rightRows do
    local value = table.remove(row, rightKey) or ""
    partners[value] = partners[value] or {}
    table.insert(partners[value], row)
end
local joined = {header}
local alone = 0
for _, left in leftRows do
    local matches = partners[left[leftKey]] or {}
    alone += if #matches == 0 then 1 else 0
    for _, right in matches do
        table.insert(joined, table.move(right, 1, #right, #left + 1, table.clone(left)))
    end
end
io.write(ctx, csv.encode(joined))
io.write_error_line(ctx, `{#joined - 1} rows joined, {alone} rows of {leftFile} have no partner`)
