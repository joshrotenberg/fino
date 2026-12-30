--!strict
-- fino: script
-- Receive JSON webhooks on this machine and append each one to a JSON Lines file.
-- The sender puts the token in WEBHOOK_TOKEN into the header `x-webhook-token`.
-- Usage: WEBHOOK_TOKEN=... fino webhook-receiver.luau FILE [PORT]
-- Replaces: a Python `http.server` handler with a `do_POST` that appends to a file
local env = require("@fino/env")
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)
local file = argv[1] or process.exit(ctx, 2, "usage: webhook-receiver.luau FILE [PORT]")
local port = tonumber(argv[2] or "0") or -1
if not (port >= 0 and port <= 65535 and port % 1 == 0) then process.exit(ctx, 2, "PORT must be a whole number from 0 to 65535") end
local token = env.get(ctx, "WEBHOOK_TOKEN") or ""
if token == "" then process.exit(ctx, 2, "set WEBHOOK_TOKEN to the token that the sender uses") end
local function receive(exchange: http.Exchange): (number, string)
    local given = ""
    for _, header in exchange.headers do
        given = if header.name == "x-webhook-token" then header.value else given
    end
    if exchange.method ~= "POST" then
        return 405, "send a POST"
    -- Comparing digests does not tell a caller how much of a guess was right.
    elseif hash.sha256(given) ~= hash.sha256(token) then
        return 401, "wrong or missing x-webhook-token"
    end
    local valid, problem = pcall(json.decode, exchange.body)
    if not valid then
        return 400, string.split(tostring(problem), "\n")[1]
    end
    -- A raw line break in JSON is only layout, so this keeps the event on one line.
    local event = string.gsub(exchange.body, "[\r\n]+", " ")
    local old = if fs.metadata(ctx, file) ~= nil then fs.read(ctx, file) else ""
    old = string.gsub(old, "([^\n])$", "%1\n") -- an old file can end without a line break
    fs.write(ctx, file, old .. event .. "\n")
    return 200, "saved"
end

task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope, port)
    io.write_line(ctx, `saving webhooks from {server.url} to {file}`)
    while true do
        local exchange = server.accept()
        local ok, status, message = pcall(receive, exchange)
        if not ok then
            io.write_error_line(ctx, `not saved: {status}`)
            status, message = 500, "not saved"
        end
        -- The sender may be gone by now. That must not stop the server.
        pcall(function()
            local writer = exchange.respond(status)
            writer.write(message .. "\n")
            writer.close()
        end)
    end
end)
