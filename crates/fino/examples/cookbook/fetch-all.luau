--!strict
-- fino: script
-- Fetch the URLs on stdin, at most N at once, and print the bodies in the input order.
-- A URL that has not finished after TIMEOUT_SECONDS for the whole list, 300 without it, counts as failed.
-- Exits with 1 when a URL fails, and 2 for wrong usage.
-- Usage: fino fetch-all.luau N [TIMEOUT_SECONDS] < urls.txt
-- Replaces: `xargs -n 1 -P 4 curl -fsS < urls.txt`, which mixes the bodies (shell)
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)
local workers = tonumber(argv[1]) or 0
local timeout = tonumber(argv[2] or "300") or 0
local usage = "usage: fetch-all.luau N [TIMEOUT_SECONDS] < urls.txt, with N from 1 to 32"
if not (workers >= 1 and workers <= 32 and timeout > 0 and timeout < math.huge) then process.exit(ctx, 2, usage) end
local urls: {string} = {}
for line in function() return io.read_line(ctx) end do
    for url in string.gmatch(line, "%S+") do
        table.insert(urls, url)
    end
end

local function fetch(scope: task.Scope, url: string): string
    local response = http.request(ctx, scope, url, {max_redirects = 5})
    local parts: {string} = {}
    for chunk in response.read do
        table.insert(parts, chunk)
    end
    return if response.status == 200 then table.concat(parts) else error(`status {response.status}`, 0)
end

-- A result is the body, or the error when `fetched` is false.
local fetched: {[number]: boolean}, results: {[number]: string} = {}, {}
-- At the time limit with_timeout raises. The bodies that have arrived are still good.
pcall(task.with_timeout, ctx, timeout, function()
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
        local reason = tostring(results[index] or `not finished in {timeout} s`)
        io.write_error_line(ctx, `{url}: {string.split(reason, "\n")[1]}`)
    end
end
if failed > 0 then process.exit(ctx, 1, `{failed} of {#urls} URLs failed`) end
