--!strict
local fs = require("@std/fs")
local workload = require("./mkdir-workload")

print(workload(".", function(path, parents)
    fs.createDirectory(path, if parents == nil then nil else {makeParents = parents})
end))
