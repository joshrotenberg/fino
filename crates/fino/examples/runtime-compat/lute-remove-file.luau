--!strict
local fs = require("@std/fs")
local process = require("@std/process")
local workload = require("./remove-file-workload")

print(workload(".", process.args[2] == "links", fs.remove))
