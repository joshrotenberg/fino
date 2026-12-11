--!strict
-- fino: script
local base64 = require("@fino/base64")
local workload = require("./base64-workload")
local result = workload(base64.encode, base64.decode)
for _, invalid in {"Zg", "Zg=", "Zg===", "Zm9v=", "Zg==\n"} do
    assert(not pcall(base64.decode, invalid), invalid)
end
print(result)
return result
