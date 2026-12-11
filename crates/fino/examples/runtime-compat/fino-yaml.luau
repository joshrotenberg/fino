--!strict
-- fino: script
local yaml = require("@fino/yaml")
local workload = require("./yaml-workload")

local result = workload(yaml.decode, yaml.null, "true", "line 2, column 11")
print(result)
return result
