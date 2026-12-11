--!strict
local net = require("@std/net")
local url = require("@std/process").args[2]
local response = net.request(url .. "/events")
assert(response.status == 200 and response.body == "data: first\n\ndata: second\n\n")
assert(net.request(url .. "/ack").status == 204)
print("sse: received both events")
