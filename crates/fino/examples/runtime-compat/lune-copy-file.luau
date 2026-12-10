local fs = require("@lune/fs")
local process = require("@lune/process")
local workload = require("./copy-file-workload")

print(workload(".", process.args[1] == "links", fs.copy))
