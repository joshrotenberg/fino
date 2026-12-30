--!strict
-- fino: script
-- Show the processes that listen on a TCP port, and signal them on request.
-- Usage: fino kill-port.luau [--signal NAME] PORT
-- Replaces: `lsof -ti tcp:3000 -s tcp:listen | xargs kill` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local usage = "usage: kill-port.luau [--signal NAME] PORT"
local signal: string? = nil
if argv[1] == "--signal" then
    signal = argv[2]
    argv = table.move(argv, 3, #argv, 1, {})
    assert(signal and string.match(signal, "^%u+%d*$"), "NAME must be a signal such as TERM or KILL")
end
assert(#argv == 1, usage)
local port = tonumber(argv[1])
if port == nil or port < 1 or port > 65535 or port % 1 ~= 0 then
    error("PORT must be a whole number from 1 to 65535", 0)
end

-- -F prints one field per line: p and the process ID, then c and the command name.
local command = {"lsof", "-nP", `-iTCP:{port}`, "-sTCP:LISTEN", "-Fpc"}
local result = process.run(ctx, command)
-- lsof also exits with 1 when it finds nothing, and then it prints no error.
if not result.success and result.stderr ~= "" then
    error(`lsof failed: {result.stderr}`, 0)
end

local pids: {string} = {}
for _, line in string.split(result.stdout or "", "\n") do
    local field, value = string.sub(line, 1, 1), string.sub(line, 2)
    if field == "p" then
        table.insert(pids, value)
    elseif field == "c" then
        io.write_line(ctx, `{value} (process {pids[#pids]}) listens on port {port}`)
    end
end
if #pids == 0 then
    error(`no process of yours listens on port {port}`, 0)
end

if signal then
    for _, pid in pids do
        local sent = process.run(ctx, {"kill", "-s", signal, pid})
        if not sent.success then
            error(`cannot signal process {pid}: {sent.stderr}`, 0)
        end
        io.write_line(ctx, `sent {signal} to process {pid}`)
    end
else
    io.write_line(ctx, "add --signal TERM to stop it")
end
