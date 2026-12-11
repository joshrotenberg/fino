--!strict
local net = require("@lune/net")
local port = assert(tonumber(require("@lune/process").args[1]))
local socket = net.tcp.connect("127.0.0.1", port)
local bytes = "tcp\0\255"
assert(socket.remotePort == port)
socket:write(bytes)
local received = ""
while #received < #bytes do
    received ..= assert(socket:read(#bytes - #received))
end
assert(received == bytes)
for _, name in {"shutdown", "shutdown_write", "shutdownWrite"} do
    local ok, value = pcall(function() return (socket :: any)[name] end)
    assert(not ok or value == nil)
end
socket:close()
assert((net.tcp :: any).listen == nil)
print("tcp: exact binary echo")
