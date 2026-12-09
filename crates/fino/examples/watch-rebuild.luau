--!strict
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")

local function build(ctx: host.Context, argv: process.Args, timeout: number): process.ExitStatus?
    local result: process.ExitStatus? = nil
    local outcome = task.scope(ctx, function(scope)
        local child = process.spawn(ctx, scope, argv)
        child.close_stdin()
        local deadline = scope.delay(timeout, function()
            scope.cancel()
        end)
        local openStreams = 2
        local function drain(read: (number?) -> string?, write: (string) -> ())
            local chunk = read(nil)
            while chunk ~= nil do
                write(chunk)
                scope.wait()
                chunk = read(nil)
            end
            openStreams -= 1
            if openStreams == 0 then
                -- Keep the direct PID owned until both streams reach EOF.
                result = child.wait()
                deadline.cancel()
            end
        end
        scope.spawn(function()
            drain(child.read_stdout, function(bytes)
                io.write(ctx, bytes)
            end)
        end)
        scope.spawn(function()
            drain(child.read_stderr, function(bytes)
                io["write-error"](ctx, bytes)
            end)
        end)
    end)
    return if outcome == "cancelled" then nil else assert(result)
end

local function main(ctx: host.Context, args: host.Args)
    assert(#args >= 4, "Usage: fino watch-rebuild.luau DIRECTORY TIMEOUT_MS BUILD_LIMIT COMMAND [ARG ...]")
    local timeout = assert(tonumber(args[2]), "expected a timeout in milliseconds")
    local limit = assert(tonumber(args[3]), "expected a build limit")
    assert(timeout > 0 and timeout % 1 == 0, "timeout must be a positive integer")
    assert(limit >= 0 and limit % 1 == 0, "build limit must be a non-negative integer")
    local command = table.move(args, 4, #args, 1, {})

    task.scope(ctx, function(scope)
        local watch = fs.watch(ctx, scope, args[1], true)
        io["write-line"](ctx, "watching " .. args[1])
        local builds = 0
        while limit == 0 or builds < limit do
            if builds > 0 then
                watch.next()
                scope.wait(0.05)
                watch.poll()
            end
            builds += 1
            io["write-line"](ctx, "build " .. tostring(builds))
            local result = build(ctx, command, timeout / 1000)
            if result == nil then
                io["write-error-line"](ctx, "build " .. tostring(builds) .. " timed out")
            else
                io["write-line"](ctx, "build " .. tostring(builds) .. " exit " .. tostring(result.status))
            end
        end
    end)
end

return {main = main}
