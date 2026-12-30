-- fino: script
-- Spawn N tasks that each yield to the scheduler twice, then count them.
local host = require("@fino/host")
local task = require("@fino/task")
local ctx, args = host.arguments(...)
local count = assert(tonumber(args[1]), "usage: tasks COUNT")

local done = 0
local started = os.clock()
task.scope(ctx, function(scope)
    for _ = 1, count do
        scope.spawn(function()
            scope.wait()
            scope.wait()
            done += 1
        end)
    end
end)
print(string.format("done=%d seconds=%.6f", done, os.clock() - started))
