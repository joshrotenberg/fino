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
socket:send("")
assert(socket:next() == "")
socket:send("", true)
assert(socket:next() == "")
assert(socket:next() == nil)
print("websocket: text, binary, empty text, empty binary, close")
