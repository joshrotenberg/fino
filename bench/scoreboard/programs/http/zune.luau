-- TechEmpower-style server: GET /plaintext and GET /json on 127.0.0.1:PORT.
local http = require("@zune/net/http/server")
local json = zune.serde.json
local port = assert(tonumber(zune.process.args[2]), "usage: http PORT")

http.serve({
    address = "127.0.0.1",
    port = port,
    reuse_address = true,
    max_connections = 4096,
    request = function(request)
        local content_type, body = "text/plain", "Hello, World!"
        if request.path == "/json" then
            content_type, body = "application/json", json.encode({message = "Hello, World!"})
        end
        return {
            status = 200,
            headers = {
                ["Content-Type"] = content_type,
                Server = "zune",
                Date = os.date("!%a, %d %b %Y %H:%M:%S GMT"),
            },
            body = body,
        }
    end,
})
