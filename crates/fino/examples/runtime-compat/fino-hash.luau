--!strict
-- fino: script
local hash = require("@fino/hash")
local workload = require("./hash-workload")
local result = workload(hash.sha256)
print(result)
return result
