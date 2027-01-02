--!strict
-- fino: script
-- Walk a directory and total file sizes by extension.
-- Exits with 1 when DIRECTORY cannot be listed.
-- Usage: fino dir-summary.luau [DIRECTORY]
-- Replaces: a Python `os.walk` loop with a `Counter` keyed by `os.path.splitext`
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local root = argv[1] or "."
local totals: {[string]: {files: number, bytes: number}} = {}
local there, info = pcall(fs.metadata, ctx, root .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 1, `cannot list {root}`) end
for entry in fs.walk(ctx, root) do
    if entry.kind == "file" then
        -- Extensions keep their dot, so no real one can equal the "(none)" label.
        local extension = string.match(entry.name, "(%.[^.]+)$") or "(none)"
        local metadata = fs.metadata(ctx, entry.path)
        local total = totals[extension] or {files = 0, bytes = 0}
        total.files += 1
        total.bytes += if metadata ~= nil then metadata.size or 0 else 0
        totals[extension] = total
    end
end

local extensions: {string} = {}
for extension in totals do
    table.insert(extensions, extension)
end
table.sort(extensions)
for _, extension in extensions do
    local total = totals[extension]
    io.write_line(ctx, string.format("%-10s %4d files %8d bytes", extension, total.files, total.bytes))
end
