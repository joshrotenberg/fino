--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local workload = require("./move-file-workload")

local ctx, args = host.arguments(...)
local results = workload(args[1] or ".", args[2] == "links", function(source, destination, overwrite)
    local options: fs.MoveFileOptions? = if overwrite == nil then nil else {overwrite = overwrite}
    fs.move_file(ctx, source, destination, options)
end)
print(results)
return results
