--!strict
-- fino: script
-- Send one line to a TCP service and print the first line of its reply.
-- Usage: fino tcp-send.luau HOST PORT LINE [TIMEOUT_SECONDS]
-- Replaces: `echo PING | nc -w 5 localhost 6379 | head -n 1` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local task = require("@fino/task")
local tcp = require("@fino/tcp")
local ctx, argv = host.arguments(...)

local usage = "usage: tcp-send.luau HOST PORT LINE [TIMEOUT_SECONDS]"
local address, line = assert(argv[1], usage), assert(argv[3], usage)
local port = tonumber(argv[2]) or error("PORT must be a number", 0)
local timeout = tonumber(argv[4] or "5") or error("TIMEOUT_SECONDS must be a number", 0)

local reply = ""
task.with_timeout(ctx, timeout, function()
    task.scope(ctx, function(scope)
        local stream = tcp.connect(ctx, scope, address, port)
        stream.write(line .. "\n")
        -- A service such as Redis keeps the connection open, so stop at the end of the line.
        for chunk in stream.read do
            reply ..= chunk
            if string.find(reply, "\n", 1, true) ~= nil then
                break
            end
        end
        stream.close()
    end)
end)
if reply == "" then
    error(`{address}:{port} closed the connection without a reply`, 0)
end
io.write_line(ctx, (string.match(reply, "^[^\r\n]*")) :: string)
