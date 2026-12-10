--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local scheduler = require("./scheduler-workload")
local ctx = host.arguments(...)

assert(task.scope(ctx, function(scope)
    scheduler(scope.spawn, scope.defer, function(seconds, callback)
        local scheduled = scope.delay(seconds, callback)
        return function()
            assert(scheduled.cancel(), "expected the Fino task handle to cancel")
        end
    end, scope.wait)
end) == "completed")
