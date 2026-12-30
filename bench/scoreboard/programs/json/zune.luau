-- Decode a JSON document ITERATIONS times, encode it ITERATIONS times, and
-- write the last encoding to OUTPUT so the harness can compare it with INPUT.
local fs = require("@zune/fs")
local json = zune.serde.json
local args = zune.process.args
local input, output, iterations = args[2], args[3], assert(tonumber(args[4]))

local text = fs.readFile(input)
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
fs.writeFile(output, encoded)
print(string.format("bytes=%d decode_seconds=%.6f encode_seconds=%.6f", #text, decoded - started, finished - decoded))
