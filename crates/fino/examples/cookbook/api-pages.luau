--!strict
-- fino: script
-- Read every page of a JSON API and write the items as one array.
-- Each page is a JSON array. The next page comes from the Link header, as in the GitHub API.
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
task.with_timeout(ctx, 300, function()
    task.scope(ctx, function(scope)
        local url: string? = first
        local pages = 0
        while url ~= nil do
            pages += 1
            assert(pages <= MAX_PAGES, `stopped after {MAX_PAGES} pages`)
            local response = http.request(ctx, scope, url, {headers = {
                {name = "accept", value = "application/json"},
                {name = "user-agent", value = "api-pages"}, -- GitHub refuses a request without one
            }})
            assert(response.status == 200, `GET {url} returned {response.status}`)
            local parts: {string} = {}
            for chunk in response.read do
                table.insert(parts, chunk)
            end
            local page = json.decode(table.concat(parts))
            assert(json.is_array(page), `{url} is not a JSON array`)
            for _, item in page :: {unknown} do
                table.insert(items, item)
            end
            url = nextLink(response.headers, url)
        end
    end)
end)
io.write_line(ctx, json.encode(items))
