--!strict
local net = require("@std/net")
local sample = require("../checksum-stream/sample")
local response = net.request(require("@std/process").args[2] .. "/snapshot")
assert(response.status == 200)
local data = assert(string.match(response.body, "^event: checksum\ndata: (.-)\n\n$"))
local row = sample.fromValue(require("@std/json").deserialize(data))
print(string.format("snapshot %d %s", row.bytes, row.sha256))
