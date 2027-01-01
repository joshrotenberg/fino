--!strict
-- fino: script
-- Show the processes that listen on a TCP port, and signal them on request.
-- Exits with 1 when nothing listens on the port or a process cannot be signalled, and 2 for wrong
-- usage or when lsof fails.
-- Usage: fino kill-port.luau [--signal NAME] PORT
-- Replaces: `lsof -ti tcp:3000 -s tcp:listen | xargs kill` (shell)
local cli = require("@fino/cli")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local function signalName(text: string): string
    return string.match(text, "^%u+%d*$") or error(`expected a signal such as TERM or KILL, got '{text}'`, 0)
end
local args = cli.parse(ctx, argv, {
    name = "kill-port",
    arguments = {port = cli.integer({help = "The port that the process listens on"})},
    options = {signal = cli.custom(signalName, {placeholder = "NAME", help = "Send this signal to the process"})},
})
local signal, port = args.signal, args.port
if port < 1 or port > 65535 then
    process.exit(ctx, 2, "PORT must be a whole number from 1 to 65535")
end

-- -F prints one field per line: p and the process ID, then c and the command name.
local command = {"lsof", "-nP", `-iTCP:{port}`, "-sTCP:LISTEN", "-Fpc"}
local result = process.run(ctx, command)
-- lsof also exits with 1 when it finds nothing, and then it prints no error.
if not result.success and result.stderr ~= "" then
    process.exit(ctx, 2, `lsof failed: {result.stderr}`)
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
    process.exit(ctx, 1, `no process of yours listens on port {port}`)
end

if signal then
    for _, pid in pids do
        local sent = process.run(ctx, {"kill", "-s", signal, pid})
        if not sent.success then
            process.exit(ctx, 1, `cannot signal process {pid}: {sent.stderr}`)
        end
        io.write_line(ctx, `sent {signal} to process {pid}`)
    end
else
    io.write_line(ctx, "add --signal TERM to stop it")
end
