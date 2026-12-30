--!strict
-- fino: script
-- Request every http link in Markdown files and list the broken ones.
-- A link ends at the first closing parenthesis. A redirect to another host counts as broken.
-- Exits with 1 when a link is broken, and 2 for wrong usage.
-- Usage: fino link-check.luau [--timeout SECONDS] FILE [FILE ...]
-- Replaces: `grep -ohE 'https?://[^)>" ]+' *.md | sort -u | xargs -n1 curl -fsSIL` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local timeout = if argv[1] == "--timeout" then tonumber(argv[2]) or 0 else 10
local files = if argv[1] == "--timeout" then table.move(argv, 3, #argv, 1, {}) else argv
if #files == 0 or not (timeout > 0 and timeout < math.huge) then
    process.exit(ctx, 2, "usage: link-check.luau [--timeout SECONDS] FILE [FILE ...]")
end
local urls: {string} = {}
for _, file in files do
    for found in string.gmatch(fs.read(ctx, file), "https?://[^%s%)>|\"'`]+") do
        -- The part after # names a place in the page and is not sent to the server.
        local url = string.gsub(string.gsub(string.gsub(found, "&amp;", "&"), "[].,;:*}\\]+$", ""), "#.*$", "")
        if table.find(urls, url) == nil then
            table.insert(urls, url)
        end
    end
end

local results: {[string]: string} = {}
local function request(scope: task.Scope, url: string)
    local ok, problem = pcall(function()
        local response = http.request(ctx, scope, url, {max_redirects = 5})
        results[url] = if response.status < 400 then "works" else `status {response.status}`
        response.close()
    end)
    if not ok then
        results[url] = string.match(tostring(problem), "^[^\n]+") or "request failed"
    end
end
-- A deadline ends a whole scope, so every eight links get their own scope.
for first = 1, #urls, 8 do
    pcall(task.with_timeout, ctx, timeout, function()
        task.scope(ctx, function(scope)
            for index = first, math.min(first + 7, #urls) do
                scope.spawn(function() request(scope, urls[index]) end)
            end
        end)
    end)
end
local broken = 0
for _, url in urls do
    local result = results[url] or `no answer in {timeout} s`
    if result ~= "works" then
        broken += 1
        io.write_line(ctx, `{url}: {result}`)
    end
end
if broken > 0 then process.exit(ctx, 1, `{broken} of {#urls} links are broken`) end
io.write_line(ctx, `{#urls} links work`)
