local fs = require("@lune/fs")
local process = require("@lune/process")
local workload = require("./remove-file-workload")

print(workload(".", process.args[1] == "links", fs.removeFile))
