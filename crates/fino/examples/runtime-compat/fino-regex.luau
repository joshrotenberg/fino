--!strict
-- fino: script
local regex = require("@fino/regex")
local workload = require("./regex-workload")
local result = workload(regex.find)
print(result)
return result
