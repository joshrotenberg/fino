-- fino: script
-- Spawn COUNT tasks that each yield to the scheduler twice, then count them.
--     tasks COUNT YIELD
-- YIELD names one of the yields below. The scoreboard passes the one that
-- yields.json marks as chosen; yield_candidates.py measures all of them.
-- With eight tasks or fewer the order of the steps is printed as well, which
-- shows whether every yield really let the other tasks run.
local host = require("@fino/host")
local task = require("@fino/task")
local ctx, args = host.arguments(...)
local count = assert(tonumber(args[1]), "usage: tasks COUNT YIELD")

local trace = if count <= 8 then {} else nil
local done = 0
local finished
local started = os.clock()
task.scope(ctx, function(scope)
    local yields = {
        wait = scope.wait,
        wait0 = function()
            scope.wait(0)
        end,
    }
    local yield = assert(yields[args[2]], "usage: tasks COUNT YIELD")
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
print(string.format("done=%d seconds=%.6f", done, (finished or os.clock()) - started))
if trace then
    print("order=" .. table.concat(trace, ","))
end
