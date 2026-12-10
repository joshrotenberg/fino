--!strict
local json = require("@std/json")
local path = require("@std/path/posix")
local workload = require("./path-workload")

local rows = workload(
    function(input) return path.format(path.normalize(input)) end,
    path.basename,
    path.dirname
)
local output: json.Array = {}
for _, row in rows do
    local values: json.Array = {}
    for _, value in row do
        table.insert(values, value)
    end
    table.insert(output, values)
end
print(json.serialize(output))
