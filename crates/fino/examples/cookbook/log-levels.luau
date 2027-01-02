--!strict
-- fino: script
-- Count the lines of a log by level and show the last error.
-- The level of a line is its first word in capitals that names one, such as WARN in "12:30 WARN disk".
-- The grep below counts every level word, so it counts a line with two of them twice.
-- Exits with 1 when FILE cannot be read or has no level, and 2 for wrong usage.
-- Usage: fino log-levels.luau FILE
-- Replaces: `grep -oE '\b(DEBUG|INFO|WARN|ERROR)\b' app.log | sort | uniq -c; grep ERROR app.log | tail -1` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv ~= 1 then process.exit(ctx, 2, "usage: log-levels.luau FILE") end
local file = argv[1]
local LEVELS = {"FATAL", "ERROR", "WARN", "INFO", "DEBUG", "TRACE"}

local counts: {[string]: number} = {}
local other = 0
local lastError: string? = nil
local read, lines = pcall(fs.read_lines, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
for number, line in lines do
    local level: string? = nil
    for word in string.gmatch(line, "%f[%w_]%u+%f[^%w_]") do
        local name = if word == "WARNING" then "WARN" else word
        if table.find(LEVELS, name) then
            level = name
            break
        end
    end
    if level == nil then
        other += 1
        continue
    end
    counts[level] = (counts[level] or 0) + 1
    if level == "ERROR" or level == "FATAL" then
        lastError = `{file}:{number}: {line}`
    end
end
if next(counts) == nil then
    process.exit(ctx, 1, `{file}: no line has a level`)
end

for _, level in LEVELS do
    if counts[level] ~= nil then
        io.write_line(ctx, string.format("%-6s%6d", level, counts[level]))
    end
end
if other > 0 then
    -- Stack traces and wrapped messages have no level of their own.
    io.write_line(ctx, string.format("%-6s%6d", "other", other))
end
if lastError ~= nil then
    io.write_line(ctx, `last error: {lastError}`)
end
