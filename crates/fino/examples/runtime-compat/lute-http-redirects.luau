--!strict
local net = require("@std/net")
local url = require("@std/process").args[2]
local workload = require("./http-redirect-workload")

workload(function(path)
    local response = net.request(url .. path)
    return response.status, response.body
end)
