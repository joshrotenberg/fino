--!strict
local task = require("@lune/task")
local net = require("@lune/net")
local process = require("@lune/process")
local workload = require("./async-workload")

workload.scheduler(task.spawn, task.defer, task.delay, task.wait, task.cancel)

-- This pin's port-zero handle reports the requested port instead of the assigned one.
local port = assert(tonumber(process.args[1]), "expected a loopback port")
local server = net.serve(port, {
    address = "127.0.0.1",
    handleRequest = function(request)
        return workload.reply(request.method, request.path, request.body, request.headers)
    end,
})
local ok, failure = pcall(function()
    workload.http(server.port, function(url, method, body, headers)
        local result = net.request({url = url, method = method, body = body, headers = headers})
        return {status = result.statusCode, ok = result.ok, headers = result.headers, body = result.body}
    end)
end)
server:stop()
assert(ok, tostring(failure))
print("http: loopback POST, bytes, headers, non-success response, server close")
