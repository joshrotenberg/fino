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

assert(port % 1 == 0 and port >= 1 and port <= 65535, "PORT must be a whole number from 1 to 65535")
assert(timeout > 0 and timeout < math.huge, "TIMEOUT_SECONDS must be more than 0")

-- The deadline is around the scope, so it also ends an attempt that gets no answer.
local ready = pcall(task.with_timeout, ctx, timeout, function()
    task.scope(ctx, function(scope)
        while not pcall(function() tcp.connect(ctx, scope, address, port).close() end) do
            scope.wait(0.1)
        end
    end)
end)
if not ready then
    error(`{address}:{port} did not accept a connection in {timeout} s`)
end
io.write_line(ctx, `{address}:{port} is ready`)
