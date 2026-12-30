--!strict
-- fino: script
-- Wait until a TCP port accepts connections, or fail after a timeout.
-- Usage: fino wait-for-port.luau HOST PORT [TIMEOUT_SECONDS]
-- Replaces: `until nc -z localhost 5432; do sleep 0.1; done` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local task = require("@fino/task")
local tcp = require("@fino/tcp")
local ctx, argv = host.arguments(...)

local usage = "usage: wait-for-port.luau HOST PORT [TIMEOUT_SECONDS]"
local address = argv[1] or error(usage)
local port = tonumber(argv[2]) or error(usage)
local timeout = tonumber(argv[3] or "30") or error(usage)

local ready = false
task.scope(ctx, function(scope)
    local waited = 0
    while not ready and waited <= timeout do
        ready = pcall(function()
            tcp.connect(ctx, scope, address, port).close()
        end)
        if not ready then
            waited += scope.wait(0.1)
        end
    end
end)
if not ready then
    error(`{address}:{port} did not accept a connection in {timeout} s`)
end
io.write_line(ctx, `{address}:{port} is ready`)
