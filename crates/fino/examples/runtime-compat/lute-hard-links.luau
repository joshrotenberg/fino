--!strict
local fs = require("@std/fs")
local process = require("@std/process")
local workload = require("./hard-link-workload")

print(workload(assert(process.args[2], "expected fixture directory"), fs.link, process.args[3] == "symlinks"))
