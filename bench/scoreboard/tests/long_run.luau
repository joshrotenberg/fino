--!strict
-- fino: script
-- A harness that runs one long program, for launch.test.luau to stop. The
-- arguments are a directory with a directory `work` in it, where the harness
-- makes its scratch directory, and `own` for a program in a session of its own.
local fs = require("@fino/fs")
local guard = require("../lib/guard")
local host = require("@fino/host")
local launch = require("../lib/launch")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

task.scope(ctx, function(scope)
    local watchman = guard.start(ctx, scope)
    watchman.protect(fs.temp_dir(ctx, scope, `{argv[1]}/work`))
    local program = {"/bin/sh", "-c", 'echo $$ >"$1/pid"; exec sleep 60', "sh", argv[1]}
    launch.run({ctx = ctx, scrub = {}, guard = watchman},
        if argv[2] == "own" then launch.own_session(program) else program, 60)
end)
