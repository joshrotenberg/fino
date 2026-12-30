-- Spawn N tasks that each yield to the scheduler twice, then count them.
local process = require("@lute/process")
local task = require("@lute/task")
local count = assert(tonumber(process.args[2]), "usage: tasks COUNT")

local done = 0
local started = os.clock()
for _ = 1, count do
    task.spawn(function()
        task.wait()
        task.wait()
        done += 1
    end)
end
while done < count do
    task.wait()
end
print(string.format("done=%d seconds=%.6f", done, os.clock() - started))
