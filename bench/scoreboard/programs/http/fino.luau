--!strict
-- fino: script
-- TechEmpower-style server: GET /plaintext and GET /json on 127.0.0.1:PORT.
local host = require("@fino/host")
local http = require("@fino/http")
local json = require("@fino/json")
local task = require("@fino/task")
local ctx, args = host.arguments(...)
local port = assert(tonumber(args[1]), "usage: http PORT")

task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope, port)
    while true do
        local exchange = server.accept()
        local content_type, body = "text/plain", "Hello, World!"
        if exchange.target == "/json" then
            content_type, body = "application/json", json.encode({message = "Hello, World!"})
        end
        -- At f9ac92e, responding raises when the client has already gone, and an
        -- uncaught error ends the server. Drop the pcall once it no longer raises.
        pcall(function()
            local writer = exchange.respond(200, {
                {name = "content-type", value = content_type},
                {name = "server", value = "fino"},
            })
            writer.write(body)
            writer.close()
        end)
    end
end)
