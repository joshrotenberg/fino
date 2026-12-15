--!strict
local net = require("@lute/net/client")
local url = require("@std/process").args[2]
local task = require("@std/task")
local text = "loopback · echo"
local bytes = "echo\0\255"
local messages: {string | buffer} = {}
local opened = false
local closed = false
local failure: string? = nil
local socket = net.websocket(url, {
    onopen = function() opened = true end,
    onmessage = function(message) table.insert(messages, message) end,
    onclose = function() closed = true end,
    onerror = function(reason) failure = reason end,
})

local function untilReady(ready: () -> boolean)
    for _ = 1, 140 do
        assert(failure == nil, failure)
        if ready() then
            return
        end
        task.wait(0.025)
    end
    error("WebSocket operation timed out")
end

untilReady(function() return opened end)
socket:send(text)
untilReady(function() return #messages >= 1 end)
assert(messages[1] == text)
socket:send(buffer.fromstring(bytes))
untilReady(function() return #messages >= 2 end)
local binary = messages[2]
assert(type(binary) == "buffer" and buffer.tostring(binary) == bytes)
socket:send("")
untilReady(function() return #messages >= 3 end)
assert(messages[3] == "")
socket:send(buffer.create(0))
untilReady(function() return #messages >= 4 and closed end)
assert(#messages == 4)
local emptyBinary = messages[4]
assert(type(emptyBinary) == "buffer" and buffer.len(emptyBinary) == 0)
print("websocket: text, binary, empty text, empty binary, close")
