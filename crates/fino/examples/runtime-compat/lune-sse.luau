--!strict
local net = require("@lune/net")
local url = require("@lune/process").args[1]
local response = net.request(url .. "/events")
assert(response.statusCode == 200 and response.body == "data: first\n\ndata: second\n\n")
assert(net.request(url .. "/ack").statusCode == 204)
print("sse: received both events")
