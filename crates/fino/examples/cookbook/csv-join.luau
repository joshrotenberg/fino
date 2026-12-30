--!strict
-- fino: script
-- Join two CSV files on a key column that both have.
-- Rows without a partner in the other file are left out. The counts for LEFT go to stderr.
-- Usage: fino csv-join.luau LEFT RIGHT KEY
-- Replaces: `join -t, <(sort orders.csv) <(sort customers.csv)` (Bash)
local array = require("@fino/array")
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

if #argv ~= 3 then
    error("usage: csv-join.luau LEFT RIGHT KEY", 0)
end
local leftFile, rightFile, key = argv[1], argv[2], argv[3]

local function load(file: string): ({string}, {{string}}, number)
    local rows = csv.decode(fs.read(ctx, file))
    local header = table.remove(rows, 1) or error(`{file}: no header row`, 0)
    for index, row in rows do
        if #row ~= #header then
            error(`{file}: row {index + 1} has {#row} fields, the header has {#header}`, 0)
        end
    end
    return header, rows, table.find(header, key) or error(`{file}: no column named {key}`, 0)
end
local leftHeader, leftRows, leftKey = load(leftFile)
local rightHeader, rightRows, rightKey = load(rightFile)

local header = table.clone(leftHeader)
for index, column in rightHeader do
    if index ~= rightKey then
        table.insert(header, if table.find(leftHeader, column) then `{column}_right` else column)
    end
end

local partners = array.group_by(function(row: {string}): string
    return row[rightKey]
end, rightRows)
local joined = {header}
local alone = 0
for _, left in leftRows do
    if partners[left[leftKey]] == nil then
        alone += 1
        continue
    end
    for _, right in partners[left[leftKey]] do
        local row = table.clone(left)
        for index, cell in right do
            if index ~= rightKey then
                table.insert(row, cell)
            end
        end
        table.insert(joined, row)
    end
end
io.write(ctx, csv.encode(joined))
io.write_error_line(ctx, `{#joined - 1} rows joined, {alone} rows of {leftFile} have no partner`)
