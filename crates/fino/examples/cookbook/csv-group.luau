--!strict
-- fino: script
-- Read CSV with a header, group rows by one column and total another.
-- Usage: fino csv-group.luau FILE GROUP_COLUMN SUM_COLUMN
local array = require("@fino/array")
local csv = require("@fino/csv")
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

local usage = "usage: csv-group.luau FILE GROUP_COLUMN SUM_COLUMN"
local file, groupColumn, sumColumn = assert(argv[1], usage), assert(argv[2], usage), assert(argv[3], usage)

local rows = csv.decode(ctx.fs.read(file))
local header = table.remove(rows, 1) or error("the file has no header row")
local groupIndex = table.find(header, groupColumn) or error("no column named " .. groupColumn)
local sumIndex = table.find(header, sumColumn) or error("no column named " .. sumColumn)

local groups = array["group-by"](function(row: {string})
    return row[groupIndex]
end, rows)
local keys: {string} = {}
for key in groups do
    table.insert(keys, key)
end
table.sort(keys)
for _, key in keys do
    local total = 0
    for _, row in groups[key] do
        local value = tonumber(row[sumIndex])
        if value == nil or value ~= value or math.abs(value) == math.huge then
            error("not a finite number: " .. row[sumIndex])
        end
        total += value
    end
    if math.abs(total) == math.huge then
        error("the total for " .. key .. " is too large")
    end
    io["write-line"](ctx, string.format("%-12s %s", key, tostring(total)))
end
