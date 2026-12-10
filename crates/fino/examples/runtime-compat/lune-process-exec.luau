--!strict
local process = require("@lune/process")
local workload = require("./lune-process-exec-workload")
workload(process.args[1], process.args[2], process.args[3])
