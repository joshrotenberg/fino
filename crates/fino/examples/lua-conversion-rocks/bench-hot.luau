--!strict
-- fino: script
local host = require("@fino/host")
local _, argv = host.arguments(...)
local calls = assert(tonumber(argv[1]))
local values = require("./check-values.lua")
for _ = 1, 1500 do values.verify("en", 42) end
local start = os.clock()
for _ = 1, calls do values.verify("en", 42) end
print(os.clock() - start)
