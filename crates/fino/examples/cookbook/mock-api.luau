--!strict
-- fino: script
-- Serve canned JSON replies from a file, to test a client without the real API.
-- The file maps a request to a reply: {"GET /users/1": {"status": 200, "body": {"name": "Ada"}}}.
-- `status` defaults to 200. A route without a query string matches any query string.
-- Exits with 1 when ROUTES_FILE cannot be read or used, and 2 for wrong usage.
-- Usage: fino mock-api.luau ROUTES_FILE [PORT]
-- Replaces: an `http.server` handler with a dictionary of canned replies (Python)
local fs = require("@fino/fs")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local file = argv[1] or process.exit(ctx, 2, "usage: mock-api.luau ROUTES_FILE [PORT]")
local port = tonumber(argv[2] or "0") or -1
if not (port >= 0 and port <= 65535 and port % 1 == 0) then process.exit(ctx, 2, "PORT must be a whole number from 0 to 65535") end

type Reply = {status: number, body: string}
local replies: {[string]: Reply} = {}
local read, text = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local parsed, routes = pcall(json.decode, text)
if not parsed then process.exit(ctx, 1, `{file}: {string.match(tostring(routes), "[^\n]+")}`) end
if type(routes) ~= "table" or json.is_array(routes) then
    process.exit(ctx, 1, file .. " must hold a JSON object")
end
for route, reply in routes :: {[string]: any} do
    if string.find(route, "^%u+ /") == nil then
        process.exit(ctx, 1, `{file}: "{route}" must look like "GET /path"`)
    elseif type(reply) ~= "table" then
        process.exit(ctx, 1, `{file}: the reply for "{route}" must be an object`)
    end
    local status = if reply.status == nil then 200 else reply.status
    if type(status) ~= "number" or status < 200 or status > 599 or status % 1 ~= 0 then
        process.exit(ctx, 1, `{file}: the status for "{route}" must be a whole number from 200 to 599`)
    end
    replies[route] = {status = status, body = if reply.body == nil then "" else json.encode(reply.body)}
end

task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope, port)
    io.write_line(ctx, `serving {file} at {server.url}`)
    while true do
        local exchange = server.accept()
        local route = `{exchange.method} {exchange.target}`
        local reply = replies[route] or replies[string.match(route, "^[^?]*") :: string]
            or {status = 404, body = json.encode({error = "no reply for " .. route})}
        io.write_line(ctx, `{route} {reply.status}`)
        -- A client that went away must not stop the server.
        pcall(function()
            local writer = exchange.respond(reply.status, {{name = "content-type", value = "application/json"}})
            writer.write(reply.body)
            writer.close()
        end)
    end
end)
