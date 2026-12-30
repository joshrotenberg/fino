-- Decode a JSON document ITERATIONS times, encode it ITERATIONS times, and
-- write the last encoding to OUTPUT so the harness can compare it with INPUT.
local fs = require("@lune/fs")
local process = require("@lune/process")
local serde = require("@lune/serde")
local input, output, iterations = process.args[1], process.args[2], assert(tonumber(process.args[3]))

local text = fs.readFile(input)
local value, encoded
local started = os.clock()
for _ = 1, iterations do
    value = serde.decode("json", text)
end
local decoded = os.clock()
for _ = 1, iterations do
    encoded = serde.encode("json", value)
end
local finished = os.clock()
fs.writeFile(output, encoded)
print(string.format("bytes=%d decode_seconds=%.6f encode_seconds=%.6f", #text, decoded - started, finished - decoded))
