-- Decode a JSON document ITERATIONS times, encode it ITERATIONS times, and
-- write the last encoding to OUTPUT so the harness can compare it with INPUT.
local fs = require("@std/fs")
local json = require("@std/json")
local process = require("@lute/process")
local input, output, iterations = process.args[2], process.args[3], assert(tonumber(process.args[4]))

local text = fs.readFileToString(input)
local value, encoded
local started = os.clock()
for _ = 1, iterations do
    value = json.deserialize(text)
end
local decoded = os.clock()
for _ = 1, iterations do
    encoded = json.serialize(value)
end
local finished = os.clock()
fs.writeStringToFile(output, encoded)
print(string.format("bytes=%d decode_seconds=%.6f encode_seconds=%.6f", #text, decoded - started, finished - decoded))
