--!strict
local task = require("@lune/task")
local scheduler = require("./scheduler-workload")

scheduler(task.spawn, task.defer, function(seconds, callback)
    local scheduled = task.delay(seconds, callback)
    return function()
        task.cancel(scheduled)
    end
end, task.wait)
