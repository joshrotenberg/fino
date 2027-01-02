--!strict
-- fino: script
-- Read every page of a JSON API and write the items as one array.
-- Each page is a JSON array. The next page comes from the Link header, as in the GitHub API.
-- Exits with 1 when a page cannot be fetched or is not an array, and 2 for wrong usage, such as a
-- malformed URL.
-- Usage: fino api-pages.luau URL
-- Replaces: a `curl -sD headers` loop that greps `rel="next"`, then `jq -s add` (shell)
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local first = argv[1] or process.exit(ctx, 2, "usage: api-pages.luau URL")
local MAX_PAGES = 1000

-- A Link header looks like: <https://host/items?page=2>; rel="next", <...>; rel="last"
local function nextLink(headers: {http.Header}, from: string): string?
    for _, header in headers do
        if header.name == "link" then
            for target, options in string.gmatch(header.value, "<([^>]*)>([^<]*)") do
                -- One link can have several names, as in rel="prev next".
                local names = string.match(string.lower(options or ""), 'rel="?([^";,]*)')
                if target and names and string.find(` {names} `, " next ", 1, true) then
                    local kept = if string.find(target, "^/") then "^%a+://[^/?]+" else "^[^?]+"
                    return if string.find(target, "^[/?]") then (string.match(from, kept) or "") .. target else target
                end
            end
        end
    end
    return nil
end

local items = json.array({} :: {unknown})
local url: string? = first
local done, problem = pcall(task.with_timeout, ctx, 300, function(): string
    local pages = 0
    while url ~= nil do
        pages += 1
        if pages > MAX_PAGES then process.exit(ctx, 1, `stopped after {MAX_PAGES} pages`) end
        local address = url :: string
        local reply = http.fetch(ctx, address, {headers = {
            {name = "accept", value = "application/json"},
            {name = "user-agent", value = "api-pages"}, -- GitHub refuses a request without one
        }})
        if reply.status ~= 200 then process.exit(ctx, 1, `GET {url} returned {reply.status}`) end
        local parsed, page = pcall(json.decode, reply.body)
        if not parsed then process.exit(ctx, 1, `{url}: {string.match(tostring(page), "[^\n]+")}`) end
        if not json.is_array(page) then process.exit(ctx, 1, `{url} is not a JSON array`) end
        for _, item in page :: {unknown} do
            table.insert(items, item)
        end
        url = nextLink(reply.headers, address)
    end
    return ""
end)
if not done then
    local invalid = string.find(tostring(problem), "http: invalid:", 1, true)
    process.exit(ctx, if invalid and url == first then 2 else 1, `GET {url}: {string.match(tostring(problem), "[^\n]+")}`)
end
io.write_line(ctx, json.encode(items))
