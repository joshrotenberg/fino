--!strict
local net = require("@lune/net")
local url = require("@lune/process").args[1]
local socket = net.socket(url)
local text = "loopback · echo"
local bytes = "echo\0\255"
socket:send(text)
assert(socket:next() == text)
socket:send(bytes, true)
assert(socket:next() == bytes)
assert(socket:next() == nil)
print("websocket: text and binary echoes")
