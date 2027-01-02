--!strict
-- fino: script
-- Compress the .log files in a directory, check each result and remove the original.
-- Without --write, only list the files. The .gz file keeps the permissions of the log, but gets a new
-- modification time and belongs to the user who runs this. Lines that are added during the run are lost.
-- A log that cannot be compressed is reported and kept. The others are still done.
-- A run that is killed can leave a `.fino-*` file, or a .gz next to its log: delete them by hand.
-- Exits with 1 when a log cannot be compressed, and 2 for wrong usage or a DIRECTORY that cannot be listed.
-- Usage: fino gzip-logs.luau [--write] DIRECTORY
-- Replaces: `gzip logs/*.log && gzip -t logs/*.gz` (shell)
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local gzip = require("@fino/gzip")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "gzip-logs",
    arguments = {directory = cli.string({help = "Where the .log files are"})},
    options = {write = cli.flag({help = "Compress the logs, not only list them"})},
})
local write, directory = args.write, args.directory

-- gzip.compress takes 4 MiB at a time. Compressed parts in a row are one valid .gz file.
local PART = 4 * 1024 * 1024

local function compress(scope: task.Scope, log: string): string
    if fs.metadata(ctx, log .. ".gz") ~= nil then error(`{log}.gz exists already`, 0) end
    if not write then return log end
    local text, parts = fs.read(ctx, log), {} :: {string}
    for start = 1, math.max(#text, 1), PART do
        local piece = string.sub(text, start, start + PART - 1)
        table.insert(parts, gzip.compress(piece))
        assert(gzip.decompress(parts[#parts]) == piece, "the compressed text does not match")
    end
    local packed = table.concat(parts)
    -- Only a finished file gets the .gz name, so an interrupted run leaves no broken archive.
    local draft = fs.temp_file(ctx, scope, directory)
    -- Writing to a copy keeps its permissions, so a private log stays private.
    fs.copy_file(ctx, log, draft, {overwrite = true})
    local readonly = assert(fs.metadata(ctx, draft)).readonly
    if readonly then process.run(ctx, {"chmod", "u+w", draft}) end
    fs.write(ctx, draft, packed)
    if readonly then process.run(ctx, {"chmod", "u-w", draft}) end
    assert(fs.read(ctx, draft) == packed, "the written file does not match")
    fs.move_file(ctx, draft, log .. ".gz")
    fs.remove_file(ctx, log)
    return `{log}: {#text} -> {#packed} bytes`
end

local there, info = pcall(fs.metadata, ctx, directory .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 2, `cannot list {directory}`) end
local listed, files = pcall(fs.glob, ctx, directory, "*.log")
if not listed then process.exit(ctx, 2, `{string.match(tostring(files), "[^\n]+")}`) end
local count, failed = 0, 0
task.scope(ctx, function(scope)
    for _, log in files do
        if string.sub(path.basename(ctx, log) or "", 1, 1) ~= "." then
            local ok, line = pcall(compress, scope, log)
            count, failed = count + 1, failed + if ok then 0 else 1
            (if ok then io.write_line else io.write_error_line)(ctx, if ok then line else `{log}: {string.split(tostring(line), "\n")[1]}`)
        end
    end
end)
if not write then
    io.write_line(ctx, `{count - failed} files to compress (add --write)`)
end
if failed > 0 then process.exit(ctx, 1, `{failed} of {count} logs cannot be compressed`) end
