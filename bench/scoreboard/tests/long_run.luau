--!strict
-- fino: script
-- A harness that runs one long program, for launch.test.luau to kill. Its
-- argument is a directory with a directory `work` in it.
local guard = require("../lib/guard")
local host = require("@fino/host")
local launch = require("../lib/launch")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

task.scope(ctx, function(scope)
    local watchman = guard.start(ctx, scope)
    watchman.protect(`{argv[1]}/work`)
    launch.run({ctx = ctx, scrub = {}, guard = watchman},
        {"/bin/sh", "-c", 'echo $$ >"$1/pid"; exec sleep 60', "sh", argv[1]}, 60)
end)
