--!strict
-- fino: script
-- Request several URLs at once and print the status and the time of each.
-- Exits with 1 when one does not answer with a 2xx status in time, and 2 for wrong usage, such as a
-- malformed URL.
-- Usage: fino health-check.luau [--timeout SECONDS] URL [URL ...]
-- Replaces: `for u in URL ...; do curl -so /dev/null -m 5 -w '%{http_code} %{time_total} %{url}\n' "$u"; done` (shell)
local cli = require("@fino/cli")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "health-check",
    about = "Request several URLs at once and print the status and the time of each.",
    arguments = {urls = cli.list(cli.string({required = true, placeholder = "URL", help = "Up to 32 addresses"}))},
    options = {timeout = cli.number({default = 5, placeholder = "SECONDS", help = "How long to wait for all of them"})},
})
local timeout, urls = args.timeout, args.urls
if timeout <= 0 then process.exit(ctx, 2, "--timeout must be more than 0") end
if #urls > 32 then process.exit(ctx, 2, "Fino opens at most 32 requests at once") end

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
    if string.find(results[index] or "", "http: invalid:", 1, true) then
        process.exit(ctx, 2, `{url}: {results[index]}`)
    end
end
for index, url in urls do
    io.write_line(ctx, `{url}  {results[index] or `no answer in {timeout} s`}`)
end
if healthy < #urls then
    process.exit(ctx, 1, `{#urls - healthy} of {#urls} URLs are not healthy`)
end
