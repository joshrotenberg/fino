--!strict
local net = require("@std/net")
local workload = require("./http-workload")
local url = workload.responseUrl(require("@std/process").args[2])
local response = net.request(url, {method = "GET"})
workload.response(response.status, response.body, response.headers["x-part"])
