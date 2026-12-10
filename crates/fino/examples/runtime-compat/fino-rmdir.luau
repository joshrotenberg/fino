--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local workload = require("./rmdir-workload")

local ctx, args = host.arguments(...)
local results = workload(args[1] or ".", args[2] == "links", function(path, recursive)
    local options: fs.RmdirOptions? = if recursive == nil then nil else {recursive = recursive}
    fs.rmdir(ctx, path, options)
end)
print(results)
return results
