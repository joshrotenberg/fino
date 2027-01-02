--!strict
-- fino: script
-- Fetch a URL, check the status and print one field of the JSON body.
-- A string prints as text. Any other value prints as JSON.
-- Exits with 1 when the request fails or the field is absent, and 2 for wrong usage, such as a
-- malformed URL.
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

local sent, reply = pcall(function() return http.fetch(ctx, url, {timeout = 10, headers = {{name = "accept", value = "application/json"}}}) end)
if not sent then
    local invalid = string.find(tostring(reply), "http: invalid:", 1, true)
    process.exit(ctx, if invalid then 2 else 1, `GET {url}: {string.match(tostring(reply), "[^\n]+")}`)
end
if reply.status ~= 200 then
    process.exit(ctx, 1, string.format("GET %s returned %d", url, reply.status))
end
local parsed, decoded = pcall(json.decode, reply.body)
if not parsed then process.exit(ctx, 1, `GET {url}: {string.match(tostring(decoded), "[^\n]+")}`) end
if type(decoded) ~= "table" then process.exit(ctx, 1, `GET {url}: the body is not a JSON object`) end
local document = decoded :: {[string]: unknown}
local value = document[field]
if value == nil then
    process.exit(ctx, 1, string.format("the response has no field %q", field))
end
io.write_line(ctx, if type(value) == "string" then value else json.encode(value))
