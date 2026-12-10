--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local workload = require("./hard-link-workload")

local ctx, args = host.arguments(...)
local root = assert(args[1], "expected fixture directory")
local results = workload(root, function(source, link)
    fs.hard_link(ctx, source, link)
end, args[2] == "symlinks")
print(results)
return results
