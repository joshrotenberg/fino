--!strict
local task = require("@std/task")
local net = require("@std/net")
local http = require("@lute/net/server")
local workload = require("./async-workload")

workload.scheduler(task.spawn, task.defer, task.delay, function(seconds)
    return task.wait(seconds)
end, task.cancel)

local server = http.serve({
    hostname = "127.0.0.1",
    port = 0,
    handler = function(request)
        return workload.reply(request.method, request.path, request.body, request.headers)
    end,
})
local ok, failure = pcall(function()
    workload.http(server.port, function(url, method, body, headers)
        return net.request(url, {method = method, body = body, headers = headers})
    end)
end)
server.close()
assert(ok, tostring(failure))
print("http: loopback POST, bytes, headers, non-success response, server close")
