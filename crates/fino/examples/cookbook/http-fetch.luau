--!strict
-- fino: script
-- Fetch a URL, check the status and print one field of the JSON body.
-- A string prints as text. Any other value prints as JSON.
-- Usage: fino http-fetch.luau URL FIELD
-- Replaces: `curl -fsS --max-time 10 URL | jq -r .name` (shell)
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local url = argv[1] or process.exit(ctx, 2, "usage: http-fetch.luau URL FIELD")
local field = argv[2] or process.exit(ctx, 2, "usage: http-fetch.luau URL FIELD")

local reply = http.fetch(ctx, url, {timeout = 10, headers = {{name = "accept", value = "application/json"}}})
if reply.status ~= 200 then
    error(string.format("GET %s returned %d", url, reply.status))
end
local document = json.decode(reply.body) :: {[string]: unknown}
local value = document[field]
if value == nil then
    error(string.format("the response has no field %q", field))
end
io.write_line(ctx, if type(value) == "string" then value else json.encode(value))
