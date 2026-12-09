--!strict
-- fino: script
local host = require("@fino/host")
local fs = require("@fino/fs")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)
local directory = assert(argv[1], "expected a directory for the fixture records")
local seconds = 0.8

local function captured()
    task.with_timeout(ctx, seconds, function()
        process.shell(ctx, [=[printf '%s' "$$" > "$1"; exec /bin/sleep 30]=],
            {ctx.path.join(directory, "captured.pid")})
    end)
end

local function scoped()
    task.with_timeout(ctx, seconds, function()
        task.scope(ctx, function(scope)
            local scratch = fs.temp_file(ctx, scope, directory)
            fs.write(ctx, ctx.path.join(directory, "scope.path"), scratch)
            local child = process.spawn(ctx, scope, {"/bin/sleep", "30"})
            fs.write(ctx, ctx.path.join(directory, "scoped.pid"), tostring(child.pid))
            child.wait()
        end)
    end)
end

local function healthy(): string
    local status, output = task.with_timeout(ctx, 2, function()
        local result = process.run(ctx, {"/usr/bin/printf", "%s", "recovered"})
        return result.status, assert(result.stdout)
    end)
    assert(status == 0)
    return output
end

if argv[2] == "captured" then
    captured()
elseif argv[2] == "scoped" then
    scoped()
end
return {captured = captured, scoped = scoped, healthy = healthy}
