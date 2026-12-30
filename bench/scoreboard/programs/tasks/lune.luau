-- Spawn N tasks that each yield to the scheduler twice, then count them.
local process = require("@lune/process")
local task = require("@lune/task")
local count = assert(tonumber(process.args[1]), "usage: tasks COUNT")

-- A zero-delay yield: go to the back of the scheduler's queue and come back
-- on its next pass. Lune's task.wait() is not one (it sleeps about 1 ms), and
-- task.defer does not resume the thread that calls it, so the resume is a
-- deferred task.spawn of this thread.
local function yield()
    task.defer(task.spawn, coroutine.running())
    coroutine.yield()
end

local done = 0
local finished
local started = os.clock()
for _ = 1, count do
    task.spawn(function()
        yield()
        yield()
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
