--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local tcp = require("@fino/tcp")
local ctx, args = host.arguments(...)
local hostname = assert(args[1])
local port = assert(tonumber(args[2]))
local stalled = tonumber(args[3])
local payload = string.rep("tls\0\255", 14_400)

if stalled ~= nil then
    local ok, reason = pcall(function()
        task.with_timeout(ctx, 1, function()
            task.scope(ctx, function(scope)
                tcp.connect(ctx, scope, hostname, stalled, {tls = true})
                error("stalled TLS connection completed")
            end)
        end)
    end)
    assert(not ok and string.find(tostring(reason), "evaluation deadline exceeded", 1, true))
    print("TCP TLS handshake deadline settled")
end

assert(task.with_timeout(ctx, 6, function()
    return task.scope(ctx, function(scope)
        local stream = tcp.connect(ctx, scope, hostname, port, {tls = true, ttl = 37})
        assert(stream.remote_address.port == port)
        assert(stream.local_address.port > 0)
        scope.spawn(function()
            local replies: {string} = {}
            local reply = stream.read(4096)
            while reply ~= nil do
                assert(#reply <= 4096)
                table.insert(replies, reply)
                reply = stream.read(4096)
            end
            assert(table.concat(replies) == "ready" .. payload)
            stream.close()
        end)
        stream.write(payload)
        stream.shutdown_write()
    end)
end) == "completed")
print("TCP TLS echoed binary data after write half-close")
