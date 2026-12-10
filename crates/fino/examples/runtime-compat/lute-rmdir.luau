--!strict
local fs = require("@std/fs")
local process = require("@std/process")
local workload = require("./rmdir-workload")

print(workload(".", process.args[2] == "links", function(path, recursive)
    fs.removeDirectory(path, if recursive == nil then nil else {recursive = recursive})
end))
