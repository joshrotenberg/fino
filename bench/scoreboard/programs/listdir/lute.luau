-- List a directory 20 times; report the entry count and the time per listing.
local fs = require("@std/fs")
local process = require("@lute/process")

local entries = 0
local started = os.clock()
for _ = 1, 20 do
    entries = #fs.listDirectory(process.args[2])
end
print(string.format("entries=%d seconds=%.6f", entries, (os.clock() - started) / 20))
