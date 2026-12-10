--!strict
-- fino: script
local host = require("@fino/host")
local workload = require("./lune-process-exec-workload")
local _, args = host.arguments(...)
workload(args[1], args[2], args[3])
