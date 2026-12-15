--!strict
local net = require("@lune/net")
local workload = require("./http-workload")
local url = workload.responseUrl(require("@lune/process").args[1])
local response = net.request({url = url, method = "GET"})
workload.response(response.statusCode, response.body, response.headers["x-part"])
