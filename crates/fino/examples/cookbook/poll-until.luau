--!strict
-- fino: script
-- Poll a job URL until the `status` in its JSON is "done", with a deadline.
-- Stops at once when the status is "failed".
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
local timeout = tonumber(argv[2] or "600") or error(usage, 0)
local interval = tonumber(argv[3] or "5") or error(usage, 0)

local last = "unknown"
local function poll(scope: task.Scope)
    local response = http.request(ctx, scope, url)
    assert(response.status == 200, `GET {url} returned {response.status}`)
    local parts: {string} = {}
    for chunk in response.read do
        table.insert(parts, chunk)
    end
    local job = json.decode(table.concat(parts)) :: {status: unknown}
    if type(job) ~= "table" or type(job.status) ~= "string" then
        error(`{url} has no text in the field "status"`, 0)
    elseif job.status ~= last then
        last = job.status
        io.write_line(ctx, last)
    end
end

local outcome = task.scope(ctx, function(scope)
    -- Cancelling the scope, unlike task.with_timeout, lets the error name the last status.
    local deadline = scope.delay(timeout, function()
        scope.cancel()
    end)
    poll(scope)
    while last ~= "done" and last ~= "failed" do
        scope.wait(interval)
        poll(scope)
    end
    deadline.cancel()
end)
if outcome == "cancelled" then
    error(`{url} was not done in {timeout} s, last status: {last}`, 0)
elseif last == "failed" then
    error(`the job at {url} failed`, 0)
end
