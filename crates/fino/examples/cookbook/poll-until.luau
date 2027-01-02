--!strict
-- fino: script
-- Poll a job URL until the `status` in its JSON is "done", with a deadline.
-- Stops at once when the status is "failed". No answer, a 5xx status or text that is not JSON only means "not yet".
-- Exits with 1 when the job failed, 124 at the deadline, and 2 for wrong usage or an answer that
-- ends the polling.
-- Usage: fino poll-until.luau URL [TIMEOUT_SECONDS] [INTERVAL_SECONDS]
-- Replaces: `until curl -fsS URL | jq -e '.status == "done"'; do sleep 5; done` (shell)
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)
local usage = "usage: poll-until.luau URL [TIMEOUT_SECONDS] [INTERVAL_SECONDS]"
local url = argv[1] or process.exit(ctx, 2, usage)
local timeout, interval = tonumber(argv[2] or "600") or -1, tonumber(argv[3] or "5") or -1
if not (timeout >= 0 and timeout < math.huge and interval >= 0 and interval < math.huge) then process.exit(ctx, 2, usage) end

local last, problem = "", "none"
local function poll()
    local ok, reply = pcall(function() return http.fetch(ctx, url) end)
    problem = if ok then `status {reply.status}` else string.split(tostring(reply), "\n")[1]
    if not ok or reply.status >= 500 then
        if string.find(problem, "http: invalid:", 1, true) then process.exit(ctx, 2, `{url}: {problem}`) end
        return
    end
    if reply.status ~= 200 then process.exit(ctx, 2, `GET {url} returned {reply.status}`) end
    local decoded, job = pcall(json.decode, reply.body)
    if not decoded then
        problem = "text that is not JSON"
    elseif type(job) ~= "table" or type(job.status) ~= "string" then
        process.exit(ctx, 2, `{url} has no text in the field "status"`)
    elseif job.status ~= last then
        last = job.status
        io.write_line(ctx, last)
    end
end

local outcome = task.scope(ctx, function(scope)
    -- Cancelling the scope, unlike task.with_timeout, lets the error name the last status.
    local deadline = scope.delay(timeout, function() scope.cancel() end)
    poll()
    while last ~= "done" and last ~= "failed" do
        scope.wait(interval)
        poll()
    end
    deadline.cancel()
end)
if outcome == "cancelled" then
    process.exit(ctx, 124, `{url} was not done in {timeout} s, last job status: "{last}", last answer: {problem}`)
elseif last == "failed" then
    process.exit(ctx, 1, `the job at {url} failed`)
end
