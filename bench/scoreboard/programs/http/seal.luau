-- TechEmpower-style server: GET /plaintext and GET /json on 127.0.0.1:PORT.
local env = require("@std/env")
local json = require("@std/json")
local server = require("@std/net/http/server")
local port = assert(tonumber(env.args[1]), "usage: http PORT")

server.serve({
    address = "127.0.0.1",
    port = port,
    handler = function(request)
        local content_type, body = "text/plain", "Hello, World!"
        if request.path == "/json" then
            content_type, body = "application/json", json.raw({message = "Hello, World!"})
        end
        return {
            status_code = "200 OK",
            content_type = content_type,
            headers = {
                Server = "seal",
                Date = os.date("!%a, %d %b %Y %H:%M:%S GMT"),
            },
            body = body,
        }
    end,
})
