--!strict
-- fino: script
-- Request several URLs at once and print the status and the time of each.
-- Fails when one does not answer with a 2xx status in time.
-- Usage: fino health-check.luau [--timeout SECONDS] URL [URL ...]
-- Replaces: `for u in URL ...; do curl -so /dev/null -m 5 -w '%{http_code} %{time_total} %{url}\n' "$u"; done` (shell)
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local usage = "usage: health-check.luau [--timeout SECONDS] URL [URL ...]"
local timeout = 5
local urls = table.clone(argv)
if urls[1] == "--timeout" then
    timeout = tonumber(urls[2]) or error("--timeout needs a number of seconds", 0)
    assert(timeout > 0 and timeout < math.huge, "--timeout must be more than 0")
    urls = table.move(urls, 3, #urls, 1, {})
end
assert(#urls > 0, usage)
assert(#urls <= 32, "Fino opens at most 32 requests at once")

local results: {[number]: string} = {}
local healthy = 0
task.scope(ctx, function(scope)
    -- End the scope early, so that one slow URL does not hide the other results.
    local deadline = scope.delay(timeout, function()
        scope.cancel()
    end)
    local pending = #urls
    for index, url in urls do
        scope.spawn(function()
            local start = os.clock()
            local ok, failure = pcall(function()
                local response = http.request(ctx, scope, url)
                response.close()
                results[index] = string.format("%d  %4d ms", response.status, (os.clock() - start) * 1000)
                if response.status >= 200 and response.status <= 299 then
                    healthy += 1
                end
            end)
            if not ok then
                results[index] = "failed: " .. string.split(tostring(failure), "\n")[1]
            end
            pending -= 1
            if pending == 0 then
                deadline.cancel()
            end
        end)
    end
end)

for index, url in urls do
    io.write_line(ctx, `{url}  {results[index] or `no answer in {timeout} s`}`)
end
if healthy < #urls then
    error(`{#urls - healthy} of {#urls} URLs are not healthy`, 0)
end
