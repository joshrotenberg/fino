--!strict
local task = require("@std/task")
local scheduler = require("./scheduler-workload")

scheduler(task.spawn, task.defer, function(seconds, callback)
    -- Lute 1.0.0 delay returns no usable handle, so retain the coroutine.
    local scheduled = coroutine.create(callback)
    task.delay(seconds, scheduled)
    return function()
        task.cancel(scheduled)
    end
end, function(seconds)
    return task.wait(seconds)
end)
