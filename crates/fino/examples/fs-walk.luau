--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx, args = host.arguments(...)

local root = assert(args[1], "expected a directory")
local depth = if args[2] ~= nil then assert(tonumber(args[2]), "expected a walk depth") else nil
local paths: {string} = {}
for entry in fs.walk(ctx, root, depth) do
    table.insert(paths, entry.path)
    print(string.format("%d %s %s", entry.depth, entry.kind, entry.name))
end
return paths
