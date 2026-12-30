-- TechEmpower-style server: GET /plaintext and GET /json on 127.0.0.1:PORT.
local net = require("@lune/net")
local process = require("@lune/process")
local serde = require("@lune/serde")
local port = assert(tonumber(process.args[1]), "usage: http PORT")

net.serve(port, {
    address = "127.0.0.1",
    handleRequest = function(request)
        local content_type, body = "text/plain", "Hello, World!"
        if request.path == "/json" then
            content_type, body = "application/json", serde.encode("json", {message = "Hello, World!"})
        end
        return {
            status = 200,
            headers = {
                ["content-type"] = content_type,
                server = "lune",
            },
            body = body,
        }
    end,
})
