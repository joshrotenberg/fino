--!strict
-- fino: script
-- Send one line to a TCP service and print the first line of its reply.
-- Exits with 1 when there is no reply, and 2 for wrong usage.
-- Usage: fino tcp-send.luau HOST PORT LINE [TIMEOUT_SECONDS]
-- Replaces: `echo PING | nc -w 5 localhost 6379 | head -n 1` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local tcp = require("@fino/tcp")
local ctx, argv = host.arguments(...)

local usage = "usage: tcp-send.luau HOST PORT LINE [TIMEOUT_SECONDS]"
if #argv < 3 then process.exit(ctx, 2, usage) end
local address, line = argv[1], argv[3]
local port = tonumber(argv[2]) or 0
local timeout = tonumber(argv[4] or "5") or 0
if not (port >= 1 and port <= 65535 and port % 1 == 0) then process.exit(ctx, 2, "PORT must be a whole number from 1 to 65535") end
if not (timeout > 0 and timeout < 2 ^ 53) then process.exit(ctx, 2, "TIMEOUT_SECONDS must be more than 0 and less than 2^53") end

local answered, reply = pcall(task.with_timeout, ctx, timeout, function(): string
    local received = ""
    task.scope(ctx, function(scope)
        local stream = tcp.connect(ctx, scope, address, port)
        stream.write(line .. "\n")
        -- A service such as Redis keeps the connection open, so stop at the end of the line.
        for chunk in stream.read do
            received ..= chunk
            if string.find(received, "\n", 1, true) ~= nil then
                break
            end
        end
        stream.close()
    end)
    return received
end)
if not answered then process.exit(ctx, 1, `{address}:{port}: {string.match(tostring(reply), "[^\n]+")}`) end
if reply == "" then
    process.exit(ctx, 1, `{address}:{port} closed the connection without a reply`)
end
io.write_line(ctx, (string.match(reply, "^[^\r\n]*")) :: string)
