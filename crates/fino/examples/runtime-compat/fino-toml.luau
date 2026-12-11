--!strict
-- fino: script
local toml = require("@fino/toml")
local workload = require("./toml-workload")

local result = workload(toml.decode, "string")
print(result)
return result
