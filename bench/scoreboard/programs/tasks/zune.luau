-- Spawn N tasks that each yield to the scheduler twice, then count them.
local task = zune.task
local count = assert(tonumber(zune.process.args[2]), "usage: tasks COUNT")

-- A zero-delay yield: go to the back of the scheduler's queue and come back
-- on its next pass. Zune's task.wait() is not one (it sleeps about 0.1 ms).
local function yield()
    task.defer(coroutine.running())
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
