--!strict
local net = require("@lune/net")
local sample = require("../checksum-stream/sample")
local response = net.request(require("@lune/process").args[1] .. "/snapshot")
assert(response.statusCode == 200)
local data = assert(string.match(response.body, "^event: checksum\ndata: (.-)\n\n$"))
local row = sample.fromValue(require("@lune/serde").decode("json", data))
print(string.format("snapshot %d %s", row.bytes, row.sha256))
