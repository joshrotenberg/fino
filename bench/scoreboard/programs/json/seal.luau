-- Decode a JSON document ITERATIONS times, encode it ITERATIONS times, and
-- write the last encoding to OUTPUT so the harness can compare it with INPUT.
local env = require("@std/env")
local fs = require("@std/fs")
local json = require("@std/json")
local input, output, iterations = env.args[1], env.args[2], assert(tonumber(env.args[3]))

local text = fs.readfile(input)
local value, encoded
local started = os.clock()
for _ = 1, iterations do
    value = json.decode(text)
end
local decoded = os.clock()
for _ = 1, iterations do
    encoded = json.raw(value)
end
local finished = os.clock()
fs.writefile(output, encoded)
print(string.format("bytes=%d decode_seconds=%.6f encode_seconds=%.6f", #text, decoded - started, finished - decoded))
