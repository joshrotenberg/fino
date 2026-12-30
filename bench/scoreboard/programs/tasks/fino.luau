--!strict
-- fino: script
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
local host = require("@fino/host")
local task = require("@fino/task")
local ctx, args = host.arguments(...)
local mode = args[1]
local count = if mode == "timer" then 0 else assert(tonumber(mode), "usage: tasks COUNT YIELD")

local trace = if count <= 8 then {} else nil
local done = 0
local finished
local started = os.clock()
task.scope(ctx, function(scope)
    local yields: {[string]: () -> ()} = {
        wait = scope.wait :: any,
        wait0 = function()
            scope.wait(0)
        end,
    }
    local yield = assert(yields[args[2]], "usage: tasks COUNT YIELD")
    if mode == "timer" then
        local fired
        scope.delay(0.005, function()
            fired = os.clock() - started
        end)
        scope.spawn(function()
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
    for index = 1, count do
        scope.spawn(function()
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
end)
if mode == "timer" then
    return
end
print(string.format("done=%d seconds=%.6f", done, (finished or os.clock()) - started))
if trace then
    print("order=" .. table.concat(trace, ","))
end
