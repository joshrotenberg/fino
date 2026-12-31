-- Spawn COUNT tasks that each yield to the scheduler twice, then count them.
--     tasks COUNT YIELD
--     tasks timer YIELD
-- YIELD names one of the yields below. The scoreboard passes the one that
-- yields.json marks as chosen; yield_candidates.luau measures all of them.
-- With eight tasks or fewer the order of the steps is printed as well, which
-- shows whether every yield really let the other tasks run.
-- `timer` is the other probe: one task sets a 5 ms timer and then does
-- nothing but yield for 0.2 s. A yield that lets due timers run has the
-- timer fire during that loop; `timer_seconds=none` says it did not.
local process = require("@lune/process")
local task = require("@lune/task")

local yields = {
    wait = task.wait,
    wait0 = function()
        task.wait(0)
    end,
    defer_spawn = function()
        task.defer(task.spawn, coroutine.running())
        coroutine.yield()
    end,
    defer_resume = function()
        task.defer(coroutine.resume, coroutine.running())
        coroutine.yield()
    end,
    defer_self = function()
        task.defer(coroutine.running())
        coroutine.yield()
    end,
}
local mode = process.args[1]
local yield = assert(yields[process.args[2]], "usage: tasks COUNT YIELD")

if mode == "timer" then
    task.spawn(function()
        local fired
        local started = os.clock()
        task.delay(0.005, function()
            fired = os.clock() - started
        end)
        local turns = 0
        while os.clock() - started < 0.2 do
            turns += 1
            yield()
        end
        print(string.format("yields=%d loop_seconds=%.6f timer_seconds=%s", turns, os.clock() - started,
            if fired then string.format("%.6f", fired) else "none"))
    end)
    return
end
local count = assert(tonumber(mode), "usage: tasks COUNT YIELD")

local trace = if count <= 8 then {} else nil
local done = 0
local finished
local started = os.clock()
for index = 1, count do
    task.spawn(function()
        if trace then table.insert(trace, "a" .. index) end
        yield()
        if trace then table.insert(trace, "b" .. index) end
        yield()
        if trace then table.insert(trace, "c" .. index) end
        done += 1
        if done == count then
            finished = os.clock()
        end
    end)
end
while not finished do
    task.wait(0.001)
end
print(string.format("done=%d seconds=%.6f", done, finished - started))
if trace then
    print("order=" .. table.concat(trace, ","))
end
