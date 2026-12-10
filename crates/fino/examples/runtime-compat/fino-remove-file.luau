--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local workload = require("./remove-file-workload")

local ctx, args = host.arguments(...)
local results = workload(args[1] or ".", args[2] == "links", function(path)
    fs.remove_file(ctx, path)
end)
print(results)
return results
