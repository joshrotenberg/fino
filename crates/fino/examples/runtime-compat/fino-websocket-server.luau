--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local ctx, args = host.arguments(...)

task.with_timeout(ctx, 12, function()
    task.scope(ctx, function(scope)
        local listener = http.listen_websocket(ctx, scope)
        fs.write(ctx, assert(args[1]), listener.url)
        for _ = 1, 2 do
            local socket = listener.accept()
            for _, kind in {"text", "binary"} do
                local message = assert(socket.receive())
                assert(message.type == kind)
                socket.send(message.data, message.type == "binary")
            end
            socket.close()
        end
    end)
end)
