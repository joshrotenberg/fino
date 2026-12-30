--!strict
-- fino: script
-- Fetch the URLs on stdin, at most N at once, and print the bodies in the input order.
-- Usage: fino fetch-all.luau N < urls.txt
-- Replaces: `xargs -n 1 -P 4 curl -fsS < urls.txt`, which mixes the bodies (shell)
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local workers = tonumber(argv[1]) or 0
assert(workers >= 1 and workers <= 32, "usage: fetch-all.luau N < urls.txt, with N from 1 to 32")
local urls: {string} = {}
for line in function() return io.read_line(ctx) end do
    for url in string.gmatch(line, "%S+") do
        table.insert(urls, url)
    end
end

local function fetch(scope: task.Scope, url: string): string
    local response = http.request(ctx, scope, url, {max_redirects = 5})
    if response.status ~= 200 then
        response.close()
        error(`status {response.status}`, 0)
    end
    local parts: {string} = {}
    for chunk in response.read do
        table.insert(parts, chunk)
    end
    return table.concat(parts)
end

-- A result is the body, or the error when `fetched` is false.
local fetched: {[number]: boolean}, results: {[number]: string} = {}, {}
task.with_timeout(ctx, 300, function()
    task.scope(ctx, function(scope)
        local nextIndex = 1
        for _ = 1, workers do
            scope.spawn(function()
                while nextIndex <= #urls do
                    local index = nextIndex
                    nextIndex += 1
                    fetched[index], results[index] = pcall(fetch, scope, urls[index])
                end
            end)
        end
    end)
end)

local failed = 0
for index, url in urls do
    if fetched[index] then
        io.write(ctx, results[index])
    else
        failed += 1
        io.write_error_line(ctx, `{url}: {string.split(tostring(results[index]), "\n")[1]}`)
    end
end
assert(failed == 0, `{failed} of {#urls} URLs failed`)
