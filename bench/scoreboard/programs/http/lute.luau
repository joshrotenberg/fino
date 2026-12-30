-- TechEmpower-style server: GET /plaintext and GET /json on 127.0.0.1:PORT.
local json = require("@std/json")
local net = require("@lute/net/server")
local process = require("@lute/process")
local port = assert(tonumber(process.args[2]), "usage: http PORT")

net.serve({
    hostname = "127.0.0.1",
    port = port,
    handler = function(request)
        local content_type, body = "text/plain", "Hello, World!"
        if request.path == "/json" then
            content_type, body = "application/json", json.serialize({message = "Hello, World!"})
        end
        return {
            status = 200,
            headers = {
                ["content-type"] = content_type,
                server = "lute",
            },
            body = body,
        }
    end,
})
