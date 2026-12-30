--!strict
-- fino: script
-- List a directory 20 times; report the entry count and the time per listing.
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx, args = host.arguments(...)

local entries = 0
local started = os.clock()
for _ = 1, 20 do
    entries = #fs.list(ctx, args[1])
end
print(string.format("entries=%d seconds=%.6f", entries, (os.clock() - started) / 20))
