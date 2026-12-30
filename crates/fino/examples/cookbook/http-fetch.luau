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
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local url = argv[1] or process.exit(ctx, 2, "usage: http-fetch.luau URL FIELD")
local field = argv[2] or process.exit(ctx, 2, "usage: http-fetch.luau URL FIELD")

local LIMIT = 16 * 1024 * 1024
local status: number, body: string = 0, ""
task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        local response = http.request(ctx, scope, url, {headers = {{name = "accept", value = "application/json"}}})
        status = response.status
        local chunks: {string} = {}
        local size = 0
        -- Read the body only for a 200, and stop at the JSON decoder's 16 MiB limit.
        local chunk = if status == 200 then response.read() else nil
        while chunk ~= nil do
            size += #chunk
            if size > LIMIT then
                error("the response is larger than 16 MiB")
            end
            table.insert(chunks, chunk)
            chunk = response.read()
        end
        response.close()
        body = table.concat(chunks)
    end)
end)

if status ~= 200 then
    error(string.format("GET %s returned %d", url, status))
end
local document = json.decode(body) :: {[string]: unknown}
local value = document[field]
if value == nil then
    error(string.format("the response has no field %q", field))
end
io.write_line(ctx, if type(value) == "string" then value else json.encode(value))
