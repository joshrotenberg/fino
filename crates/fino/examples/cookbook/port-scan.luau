--!strict
-- fino: script
-- Print which of the given ports on this machine accept connections.
-- Checks 127.0.0.1. Exits with 1 when no port is open, and 2 for wrong usage.
-- A port that gives no answer holds the script up until the system gives up, which can take minutes.
-- Usage: fino port-scan.luau PORT|FIRST-LAST [...]
-- Replaces: `for p in 3000 5432 8080; do nc -z 127.0.0.1 $p && echo $p; done` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local tcp = require("@fino/tcp")
local ctx, argv = host.arguments(...)

if #argv == 0 then process.exit(ctx, 2, "usage: port-scan.luau PORT|FIRST-LAST [...]") end
local WORKERS = 16

local ports: {number} = {}
for _, argument in argv do
    local from, to = string.match(argument, "^(%d+)%-(%d+)$")
    local first = tonumber(from or string.match(argument, "^%d+$") or "") or 0
    local last = tonumber(to) or first
    if first < 1 or last > 65535 or first > last then
        process.exit(ctx, 2, `"{argument}" is not a port or a range such as 8000-8010`)
    end
    for port = first, last do
        table.insert(ports, port)
    end
end

local open: {[number]: boolean} = {}
task.scope(ctx, function(scope)
    local nextIndex = 1
    for _ = 1, WORKERS do
        scope.spawn(function()
            while nextIndex <= #ports do
                local port = ports[nextIndex]
                nextIndex += 1
                open[port] = pcall(function()
                    tcp.connect(ctx, scope, "127.0.0.1", port).close()
                end)
            end
        end)
    end
end)

local count = 0
for _, port in ports do
    if open[port] then
        open[port] = false -- a port can be in two of the ranges
        count += 1
        io.write_line(ctx, tostring(port))
    end
end
if count == 0 then
    process.exit(ctx, 1, `none of {#ports} ports are open`)
end
