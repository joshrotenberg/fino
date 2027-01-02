--!strict
-- fino: script
-- Read CSV with a header, group rows by one column and total another.
-- Exits with 1 when FILE cannot be read or totalled, and 2 for wrong usage.
-- Usage: fino csv-group.luau FILE GROUP_COLUMN SUM_COLUMN
-- Replaces: a Python `csv.DictReader` loop with a `defaultdict(float)`
local array = require("@fino/array")
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local usage = "usage: csv-group.luau FILE GROUP_COLUMN SUM_COLUMN"
if #argv < 3 then process.exit(ctx, 2, usage) end
local file, groupColumn, sumColumn = argv[1], argv[2], argv[3]

local read, text = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local parsed, rows = pcall(csv.decode, text)
if not parsed then process.exit(ctx, 1, `{file}: {string.match(tostring(rows), "[^\n]+")}`) end
local header = table.remove(rows, 1) or process.exit(ctx, 1, "the file has no header row")
local groupIndex = table.find(header, groupColumn) or process.exit(ctx, 1, "no column named " .. groupColumn)
local sumIndex = table.find(header, sumColumn) or process.exit(ctx, 1, "no column named " .. sumColumn)

for number, row in rows do
    if row[groupIndex] == nil then process.exit(ctx, 1, `{file}: row {number + 1} has no {groupColumn}`) end
end
local groups = array.group_by(function(row: {string})
    return row[groupIndex]
end, rows)
local keys: {string} = {}
for key in groups do
    table.insert(keys, key)
end
table.sort(keys)
-- Total every group before writing, so rejected input prints no partial report.
local report: {string} = {}
for _, key in keys do
    local total = 0
    for _, row in groups[key] do
        local value = tonumber(row[sumIndex] or "")
        if value == nil or value ~= value or math.abs(value) == math.huge then
            process.exit(ctx, 1, string.format("%s is not a finite number in group %s", sumColumn, key))
            return -- so that the checker knows that value is a number
        end
        total += value
    end
    if math.abs(total) == math.huge then
        process.exit(ctx, 1, "the total for " .. key .. " is too large")
    end
    table.insert(report, string.format("%-12s %s", key, tostring(total)))
end
for _, line in report do
    io.write_line(ctx, line)
end
