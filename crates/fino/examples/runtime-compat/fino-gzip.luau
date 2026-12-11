--!strict
-- fino: script
local gzip = require("@fino/gzip")
local workload = require("./gzip-workload")
local result = workload(gzip.compress, gzip.decompress, true)
print(result)
return result
