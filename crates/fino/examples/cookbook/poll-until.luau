--!strict
-- fino: script
-- Poll a job URL until the `status` in its JSON is "done", with a deadline.
-- Stops at once when the status is "failed". No answer, a 5xx status or text that is not JSON only means "not yet".
-- Usage: fino poll-until.luau URL [TIMEOUT_SECONDS] [INTERVAL_SECONDS]
-- Replaces: `until curl -fsS URL | jq -e '.status == "done"'; do sleep 5; done` (shell)
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local json = require("@fino/json")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)
local usage = "usage: poll-until.luau URL [TIMEOUT_SECONDS] [INTERVAL_SECONDS]"
local url = assert(argv[1], usage)
local timeout, interval = tonumber(argv[2] or "600") or -1, tonumber(argv[3] or "5") or -1
assert(timeout >= 0 and timeout < math.huge and interval >= 0 and interval < math.huge, usage)
local function get(scope: task.Scope): (number, string)
    local response = http.request(ctx, scope, url)
    local parts: {string} = {}
    for chunk in response.read do
        table.insert(parts, chunk)
    end
    return response.status, table.concat(parts)
end

local last, problem = "", "none"
local function poll(scope: task.Scope)
    local ok, status, body = pcall(get, scope)
    problem = if ok then `status {status}` else string.split(tostring(status), "\n")[1]
    if not ok or status >= 500 then
        assert(string.find(problem, "http: invalid:", 1, true) == nil, problem)
        return
    end
    assert(status == 200, `GET {url} returned {status}`)
    local decoded, job = pcall(json.decode, body)
    if not decoded then
        problem = "text that is not JSON"
    elseif type(job) ~= "table" or type(job.status) ~= "string" then
        error(`{url} has no text in the field "status"`, 0)
    elseif job.status ~= last then
        last = job.status
        io.write_line(ctx, last)
    end
end

local outcome = task.scope(ctx, function(scope)
    -- Cancelling the scope, unlike task.with_timeout, lets the error name the last status.
    local deadline = scope.delay(timeout, function() scope.cancel() end)
    poll(scope)
    while last ~= "done" and last ~= "failed" do
        scope.wait(interval)
        poll(scope)
    end
    deadline.cancel()
end)
if outcome == "cancelled" then
    error(`{url} was not done in {timeout} s, last job status: "{last}", last answer: {problem}`, 0)
elseif last == "failed" then
    error(`the job at {url} failed`, 0)
end
