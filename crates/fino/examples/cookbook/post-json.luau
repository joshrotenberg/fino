--!strict
-- fino: script
-- Post the JSON on stdin to a URL with a bearer token, and print the reply.
-- The token comes from API_TOKEN, so it stays out of the shell history and the process list.
-- Exits with 1 when stdin is not JSON or the request fails, and 2 for wrong usage, such as a
-- malformed URL.
-- Usage: API_TOKEN=... fino post-json.luau URL < body.json
-- Replaces: `curl -fsS -H "Authorization: Bearer $API_TOKEN" --json @- URL < body.json` (shell)
local env = require("@fino/env")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local url = argv[1] or process.exit(ctx, 2, "usage: post-json.luau URL < body.json")
local token = env.get(ctx, "API_TOKEN") or ""
if token == "" then
    process.exit(ctx, 2, "set API_TOKEN to the bearer token")
end

local body = io.read_all(ctx)
-- Decode only to check. The text is sent as it came.
local valid, problem = pcall(json.decode, body)
if not valid then
    process.exit(ctx, 1, "cannot read stdin as JSON: " .. string.split(tostring(problem), "\n")[1])
end

local sent, reply = pcall(function() return http.fetch(ctx, url, {
    method = "POST",
    headers = {
        {name = "authorization", value = "Bearer " .. token},
        {name = "content-type", value = "application/json"},
        {name = "accept", value = "application/json"},
    },
    body = body,
    timeout = 30,
}) end)
if not sent then
    local invalid = string.find(tostring(reply), "http: invalid:", 1, true)
    process.exit(ctx, if invalid then 2 else 1, `POST {url}: {string.match(tostring(reply), "[^\n]+")}`)
end
if reply.status < 200 or reply.status > 299 then
    -- An API usually explains a refusal in the body.
    process.exit(ctx, 1, `POST {url} returned {reply.status}: {reply.body}`)
end
if reply.body ~= "" then
    io.write_line(ctx, reply.body)
end
