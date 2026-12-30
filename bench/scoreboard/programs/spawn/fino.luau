--!strict
-- fino: script
-- Run /bin/true 200 times, one after another, waiting for each to exit.
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local ok = 0
local started = os.clock()
for _ = 1, 200 do
    if process.run(ctx, {"/bin/true"}).success then
        ok += 1
    end
end
print(string.format("ok=%d seconds=%.6f", ok, os.clock() - started))
