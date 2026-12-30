--!strict
-- fino: script
-- Compress the .log files in a directory, check each result and remove the original.
-- Without --write, only list the files. The .gz file keeps the permissions of the log, but gets a new
-- modification time and belongs to the user who runs this. Lines that are added during the run are lost.
-- Usage: fino gzip-logs.luau [--write] DIRECTORY
-- Replaces: `gzip logs/*.log && gzip -t logs/*.gz` (shell)
local fs = require("@fino/fs")
local gzip = require("@fino/gzip")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)
local write = argv[1] == "--write"
local directory = argv[if write then 2 else 1] or error("usage: gzip-logs.luau [--write] DIRECTORY")

-- gzip.compress takes 4 MiB at a time. Compressed parts in a row are one valid .gz file.
local PART = 4 * 1024 * 1024

local logs: {string} = {}
for _, log in fs.glob(ctx, directory, "*.log") do
    if string.sub(path.basename(ctx, log) or "", 1, 1) ~= "." then
        assert(fs.metadata(ctx, log .. ".gz") == nil, `{log}.gz exists already`)
        table.insert(logs, log)
    end
end

-- Write the .gz file, read it back and return its size.
local function compress(log: string, target: string, text: string): number
    local parts: {string} = {}
    for start = 1, math.max(#text, 1), PART do
        table.insert(parts, gzip.compress(string.sub(text, start, start + PART - 1)))
    end
    fs.write(ctx, target, table.concat(parts))
    local saved, position = fs.read(ctx, target), 1
    local restored: {string} = {}
    for _, part in parts do
        table.insert(restored, gzip.decompress(string.sub(saved, position, position + #part - 1)))
        position += #part
    end
    assert(position == #saved + 1 and table.concat(restored) == text, `{target} does not match {log}`)
    return #saved
end

for _, log in logs do
    if write then
        local target, text = log .. ".gz", fs.read(ctx, log)
        -- Writing to a copy keeps its permissions, so a private log stays private.
        fs.copy_file(ctx, log, target)
        local ok, size = pcall(compress, log, target, text)
        fs.remove_file(ctx, if ok then log else target)
        io.write_line(ctx, if ok then `{log}: {#text} -> {size} bytes` else error(size, 0))
    else
        io.write_line(ctx, log)
    end
end
if not write then
    io.write_line(ctx, `{#logs} files to compress (add --write)`)
end
