--!strict
-- fino: script
-- List files with the same content, and the space the extra copies use.
-- Empty files are left out. A file that cannot be read, or is over 1 GiB, is skipped with a message. A directory that cannot be read ends the run.
-- Exits with 1 when DIRECTORY cannot be listed.
-- Usage: fino find-duplicates.luau [DIRECTORY]
-- Replaces: `find . -type f -size +0 -exec sha256sum {} + | sort | uniq -w64 -D` (shell)
local array = require("@fino/array")
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

type File = {path: string, size: number}

local files: {File} = {}
local root = argv[1] or "."
local there, info = pcall(fs.metadata, ctx, root .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 1, `cannot list {root}`) end
for entry in fs.walk(ctx, root) do
    local metadata = if entry.kind == "file" then fs.metadata(ctx, entry.path) else nil
    if metadata ~= nil then
        table.insert(files, {path = entry.path, size = metadata.size or 0})
    end
end

-- hash.sha256 takes at most 16 MiB, so a larger file gets one digest for each piece.
local PIECE = 16 * 1024 * 1024
local function digests(file: File): string
    local ok, contents = pcall(fs.read, ctx, file.path)
    if not ok then
        io.write_error_line(ctx, `skipped {file.path}: {string.match(tostring(contents), "^[^\n]+")}`)
        return file.path
    end
    local found = ""
    for first = 1, #contents, PIECE do
        found ..= hash.sha256(string.sub(contents, first, first + PIECE - 1))
    end
    return found
end

-- Only files of equal size can match, so most files are never read.
local sets: {{File}} = {}
for size, sameSize in array.group_by(function(file: File) return file.size end, files) do
    if size > 0 and #sameSize > 1 then
        for _, set in array.group_by(digests, sameSize) do
            if #set > 1 then
                table.insert(sets, set)
            end
        end
    end
end
table.sort(sets, function(a: {File}, b: {File}) return a[1].path < b[1].path end)

local wasted = 0
for _, set in sets do
    io.write_line(ctx, `{set[1].size} bytes`)
    for _, file in set do
        io.write_line(ctx, "  " .. file.path)
    end
    wasted += set[1].size * (#set - 1)
end
io.write_line(ctx, `{#sets} sets of duplicates, {wasted} bytes to save`)
