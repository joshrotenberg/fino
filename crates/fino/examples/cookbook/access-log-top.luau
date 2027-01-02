--!strict
-- fino: script
-- Show the most requested paths and the status codes in a web server log.
-- Reads the common and combined formats of nginx and Apache. Query strings are left out.
-- Exits with 1 when FILE cannot be read or is not an access log, and 2 for wrong usage.
-- Usage: fino access-log-top.luau FILE [COUNT]
-- Replaces: `awk '{print $7}' access.log | cut -d'?' -f1 | sort | uniq -c | sort -rn | head` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv < 1 or #argv > 2 then process.exit(ctx, 2, "usage: access-log-top.luau FILE [COUNT]") end
local file = argv[1]
local limit = tonumber(argv[2] or "10") or 0
if limit < 1 or limit % 1 ~= 0 then
    process.exit(ctx, 2, "COUNT must be a positive whole number")
end

local paths: {[string]: number}, statuses: {[string]: number} = {}, {}
local skipped = 0
local read, lines = pcall(fs.read_lines, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
for _, line in lines do
    local request, status = string.match(line, '"(.-)" (%d%d%d) ')
    if request == nil or status == nil then
        skipped += 1
        continue
    end
    -- A broken request, such as TLS sent to a plain port, has no path. Count it as "-".
    local path = string.match(request, "^%u+ ([^ ?]+)") or "-"
    paths[path] = (paths[path] or 0) + 1
    statuses[status] = (statuses[status] or 0) + 1
end
if next(statuses) == nil then
    process.exit(ctx, 1, `{file}: no line looks like an access log entry`)
end

local function report(title: string, counts: {[string]: number}, rows: number)
    local names: {string} = {}
    for name in counts do
        table.insert(names, name)
    end
    table.sort(names, function(a, b)
        return if counts[a] == counts[b] then a < b else counts[a] > counts[b]
    end)
    io.write_line(ctx, title)
    for index = 1, math.min(rows, #names) do
        io.write_line(ctx, string.format("%7d  %s", counts[names[index]], names[index]))
    end
end
report("paths", paths, limit)
report("status codes", statuses, math.huge)
if skipped > 0 then
    io.write_error_line(ctx, `skipped {skipped} lines in another format`)
end
