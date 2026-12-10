--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local workload = require("./mkdir-workload")

local ctx, args = host.arguments(...)
local results = workload(args[1] or ".", function(path, parents)
    local options: fs.MkdirOptions? = if parents == nil then nil else {parents = parents}
    fs.mkdir(ctx, path, options)
end)
print(results)
return results
