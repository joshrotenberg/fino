--!strict
local net = require("@lune/net")
local url = require("@lune/process").args[1]
local response = net.request(url .. "/events")
local expected = ": ping\r\nevent: update\r\nid: 7\r\nretry: 125\r\n"
    .. "data: first\r\ndata: λ🧪\r\n\r\ndata: second\n\n"
assert(response.statusCode == 200 and response.body == expected)
assert(net.request(url .. "/ack").statusCode == 204)
print("sse: received both events")
