--!strict
local net = require("@lune/net")
local url = require("@lune/process").args[1]
local workload = require("./http-redirect-workload")

workload(function(path)
    local response = net.request({url = url .. path})
    return response.statusCode, response.body
end)
