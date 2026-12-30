-- Spawn N tasks that each yield to the scheduler twice, then count them.
local process = require("@lute/process")
local task = require("@lute/task")
local count = assert(tonumber(process.args[2]), "usage: tasks COUNT")

-- A zero-delay yield: in Lute, task.wait() without a duration resumes the
-- thread on the scheduler's next pass.
local yield = task.wait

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
