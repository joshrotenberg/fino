--!strict
-- fino: script
-- Compress the .log files in a directory, check each result and remove the original.
-- Without --write, only list the files.
-- Usage: fino gzip-logs.luau [--write] DIRECTORY
-- Replaces: `gzip logs/*.log && gzip -t logs/*.gz` (shell)
local fs = require("@fino/fs")
local gzip = require("@fino/gzip")
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

local write = argv[1] == "--write"
local directory = argv[if write then 2 else 1] or error("usage: gzip-logs.luau [--write] DIRECTORY")

-- gzip.compress takes 4 MiB at a time. Compressed parts in a row are one valid .gz file.
local PART = 4 * 1024 * 1024

local logs = fs.glob(ctx, directory, "*.log")
for _, log in logs do
    if fs.metadata(ctx, log .. ".gz") ~= nil then
        error(`{log}.gz exists already`)
    end
end

for _, log in logs do
    if not write then
        io.write_line(ctx, log)
        continue
    end
    local text = fs.read(ctx, log)
    local parts: {string} = {}
    for start = 1, math.max(#text, 1), PART do
        table.insert(parts, gzip.compress(string.sub(text, start, start + PART - 1)))
    end
    local target = log .. ".gz"
    fs.write(ctx, target, table.concat(parts))

    -- Read the file back, so the original goes only when the disk holds a good copy.
    local saved, position = fs.read(ctx, target), 1
    local restored: {string} = {}
    for _, part in parts do
        table.insert(restored, gzip.decompress(string.sub(saved, position, position + #part - 1)))
        position += #part
    end
    if position ~= #saved + 1 or table.concat(restored) ~= text then
        error(`{target} does not match {log}, which was kept`)
    end
    fs.remove_file(ctx, log)
    io.write_line(ctx, `{log}: {#text} -> {#saved} bytes`)
end
if not write then
    io.write_line(ctx, `{#logs} files to compress (add --write)`)
end
