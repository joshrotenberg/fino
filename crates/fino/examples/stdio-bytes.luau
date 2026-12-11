--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

local chunk = io.read(ctx, 4096)
while chunk do
    io.write(ctx, chunk)
    chunk = io.read(ctx, 4096)
end
