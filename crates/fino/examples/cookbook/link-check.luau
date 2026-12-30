--!strict
-- fino: script
-- Request every http link in Markdown files and list the broken ones.
-- Usage: fino link-check.luau FILE [FILE ...]
-- Replaces: `grep -oE 'https?://[^)>" ]+' *.md | sort -u | xargs -n1 curl -fsSIL` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

assert(#argv > 0, "usage: link-check.luau FILE [FILE ...]")
local WORKERS = 8

local urls: {string} = {}
for _, file in argv do
    for url in string.gmatch(fs.read(ctx, file), "https?://[^%s%)>\"'`]+") do
        local trimmed = string.gsub(url, "[.,;:]+$", "")
        if table.find(urls, trimmed) == nil then
            table.insert(urls, trimmed)
        end
    end
end

local problems: {[string]: string} = {}
task.with_timeout(ctx, 60, function()
    task.scope(ctx, function(scope)
        local nextIndex = 1
        for _ = 1, WORKERS do
            scope.spawn(function()
                while nextIndex <= #urls do
                    local url = urls[nextIndex]
                    nextIndex += 1
                    local response: http.Response
                    local ok, failure = pcall(function()
                        response = http.request(ctx, scope, url, {max_redirects = 5})
                    end)
                    if not ok then
                        problems[url] = string.match(tostring(failure), "^[^\n]+") or "request failed"
                    else
                        if response.status >= 400 then
                            problems[url] = `status {response.status}`
                        end
                        response.close()
                    end
                end
            end)
        end
    end)
end)

local broken = 0
for _, url in urls do
    if problems[url] ~= nil then
        broken += 1
        io.write_line(ctx, `{url}: {problems[url]}`)
    end
end
if broken > 0 then
    error(`{broken} of {#urls} links are broken`)
end
io.write_line(ctx, `{#urls} links work`)
