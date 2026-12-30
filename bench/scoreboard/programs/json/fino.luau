--!strict
-- fino: script
-- Decode a JSON document ITERATIONS times, encode it ITERATIONS times, and
-- write the last encoding to OUTPUT so the harness can compare it with INPUT.
local fs = require("@fino/fs")
local host = require("@fino/host")
local json = require("@fino/json")
local ctx, args = host.arguments(...)
local input, output, iterations = args[1], args[2], assert(tonumber(args[3]))

local text = fs.read(ctx, input)
local value, encoded
local started = os.clock()
for _ = 1, iterations do
    value = json.decode(text)
end
local decoded = os.clock()
for _ = 1, iterations do
    encoded = json.encode(value)
end
local finished = os.clock()
fs.write(ctx, output, encoded :: string)
print(string.format("bytes=%d decode_seconds=%.6f encode_seconds=%.6f", #text, decoded - started, finished - decoded))
