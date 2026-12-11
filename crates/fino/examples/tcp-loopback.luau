--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local tcp = require("@fino/tcp")
local ctx, args = host.arguments(...)

local payload = string.rep("echo\0\255", 9000)

local function readAll(stream: tcp.Stream): string
    local pieces: {string} = {}
    local piece = stream.read(4096)
    while piece ~= nil do
        assert(#piece <= 4096)
        table.insert(pieces, piece)
        piece = stream.read(4096)
    end
    return table.concat(pieces)
end

assert(task.with_timeout(ctx, 5, function()
    return task.scope(ctx, function(scope)
        local listener = tcp.listen(ctx, scope)
        local port = listener.address.port
        assert(listener.address.ip == "127.0.0.1" and port > 0)
        scope.spawn(function()
            local peer = listener.accept()
            assert(peer.local_address.port == port and peer.remote_address.ip == "127.0.0.1")
            listener.close()
            local received = readAll(peer)
            assert(received == payload)
            peer.write(received)
            peer.shutdown_write()
            peer.close()
        end)

        local stream = tcp.connect(ctx, scope, "localhost", port)
        assert(stream.remote_address.port == port and stream.local_address.port > 0)
        local reader = scope.spawn(function()
            stream.read()
            error("cancelled TCP reader resumed")
        end)
        assert(reader.cancel())
        stream.write(payload)
        stream.shutdown_write()
        stream.shutdown_write()
        local written, reason = pcall(function() stream.write("too late") end)
        assert(not written and string.find(tostring(reason), "@fino/tcp: closed:", 1, true))
        assert(readAll(stream) == payload)
        assert(stream.read() == nil)
        stream.close()
        stream.close()
    end)
end) == "completed")
print("TCP echoed binary data after write half-close")

local port = tonumber(args[1])
if port ~= nil then
    local function started(stream: tcp.Stream)
        local value = ""
        while #value < 7 do
            value ..= assert(stream.read(7 - #value))
        end
        assert(value == "started")
    end

    local received = false
    local timed, deadline = pcall(function()
        task.with_timeout(ctx, 0.8, function()
            task.scope(ctx, function(scope)
                local stream = tcp.connect(ctx, scope, "127.0.0.1", port)
                stream.write("D")
                started(stream)
                received = true
                stream.read()
                error("deadline TCP read resumed")
            end)
        end)
    end)
    assert(received and not timed and string.find(tostring(deadline), "evaluation deadline exceeded", 1, true))
    print("TCP deadline closed the stream")

    assert(task.with_timeout(ctx, 4, function()
        return task.scope(ctx, function(scope)
            local stream = tcp.connect(ctx, scope, "127.0.0.1", port)
            stream.write("C")
            started(stream)
            scope.defer(function() assert(scope.cancel()) end)
            stream.read()
            error("cancelled TCP read resumed")
        end)
    end) == "cancelled")
    print("TCP scope cancellation closed the stream")

    assert(task.with_timeout(ctx, 5, function()
        return task.scope(ctx, function(scope)
            local stream = tcp.connect(ctx, scope, "127.0.0.1", port)
            stream.write("N\0\255")
            stream.shutdown_write()
            assert(readAll(stream) == "next\0\255")
        end)
    end) == "completed")
    print("TCP opened a follow-up in the same VM")
end
