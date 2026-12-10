--!strict
local fs = require("@std/fs")
local process = require("@std/process")
local workload = require("./copy-file-workload")

print(workload(".", process.args[2] == "links", function(source, destination)
    fs.copy(source, destination)
end))
