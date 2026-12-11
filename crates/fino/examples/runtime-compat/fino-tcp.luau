--!strict
-- fino: script
local host = require("@fino/host")
local tcp = require("@fino/tcp")
local task = require("@fino/task")
local ctx, args = host.arguments(...)
local port = assert(tonumber(args[1]))
local ttl = tonumber(args[3])
local bytes = "tcp\0\255"

task.with_timeout(ctx, 4, function()
    task.scope(ctx, function(scope)
        local socket = tcp.connect(ctx, scope, args[2] or "127.0.0.1", port, {ttl = ttl})
        assert(socket.remote_address.port == port)
        socket.write(bytes)
        socket.shutdown_write()
        local received = ""
        while #received < #bytes do
            received ..= assert(socket.read(#bytes - #received))
        end
        assert(received == bytes and socket.read() == nil)
        socket.close()
    end)
end)
print("tcp: exact binary echo")
