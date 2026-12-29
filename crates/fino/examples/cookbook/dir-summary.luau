--!strict
-- fino: script
-- Walk a directory and total file sizes by extension.
-- Usage: fino dir-summary.luau [DIRECTORY]
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

local root = argv[1] or "."
local totals: {[string]: {files: number, bytes: number}} = {}
for entry in fs.walk(ctx, root) do
    if entry.kind == "file" then
        -- The empty string stands for "no extension", which no real extension can equal.
        local extension = string.match(entry.name, "%.([^.]+)$") or ""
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
    io["write-line"](ctx, string.format("%-10s %4d files %8d bytes", if extension == "" then "(none)" else extension, total.files, total.bytes))
end
