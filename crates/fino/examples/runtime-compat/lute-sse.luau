--!strict
local net = require("@std/net")
local url = require("@std/process").args[2]
local response = net.request(url .. "/events")
local expected = ": ping\r\nevent: update\r\nid: 7\r\nretry: 125\r\n"
    .. "data: first\r\ndata: λ🧪\r\n\r\ndata: second\n\n"
assert(response.status == 200 and response.body == expected)
assert(net.request(url .. "/ack").status == 204)
print("sse: received both events")
