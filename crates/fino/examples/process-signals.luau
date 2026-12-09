--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

local function readLine(read: (number?) -> string?): string
    local bytes: {string} = {}
    while true do
        local byte = assert(read(1), "expected a complete line")
        if byte == "\n" then
            return table.concat(bytes)
        end
        table.insert(bytes, byte)
    end
end

local saved: process.Child? = nil
assert(task.scope(ctx, function(scope)
    local timer = scope.delay(5, function()
        error("TERM fixture timed out")
    end)
    local child = process.spawn_shell(ctx, scope, [=[
        trap 'printf "handled\n"; exit 23' TERM
        exec 3<&0
        (
            trap - TERM
            printf 'background ready\n' >&2
            IFS= read -r ignored
        ) <&3 &
        printf 'ready\n'
        wait
    ]=])
    saved = child
    assert(readLine(child.read_stdout) == "ready")
    assert(readLine(child.read_stderr) == "background ready")
    print("live " .. child.pid)
    assert(child.signal("TERM"))
    assert(readLine(child.read_stdout) == "handled")
    -- The background process holds stdout open until it also receives TERM.
    assert(child.read_stdout() == nil)
    local exit = child.wait()
    assert(exit.status == 23 and exit.signal == nil)
    assert(not child.signal("KILL"))
    assert(child.wait().status == 23)
    assert(timer.cancel())
    print("TERM handled with status 23")
end) == "completed")
local closed, failure = pcall(assert(saved).signal, "KILL")
assert(not closed and string.find(tostring(failure), "scope is closed", 1, true))

assert(task.scope(ctx, function(scope)
    local timer = scope.delay(5, function()
        error("pipeline signal fixture timed out")
    end)
    local command = {"/bin/sh", "-c", "printf r >&2; exec /bin/sleep 30"}
    local pipeline = process.pipeline(ctx, scope, {command, command})
    assert(pipeline.read_stderr(1, 1) == "r" and pipeline.read_stderr(2, 1) == "r")
    print(string.format("live %d %d", pipeline.pids[1], pipeline.pids[2]))
    assert(pipeline.signal(1, "KILL"))
    assert(pipeline.signal(2, "TERM"))
    local exits = pipeline.wait()
    local first = assert(exits[1].signal)
    local second = assert(exits[2].signal)
    assert(exits[1].status == 128 + first and exits[2].status == 128 + second)
    assert(first ~= second and not pipeline.signal(2, "TERM"))
    assert(timer.cancel())
    print(string.format("pipeline signals %d %d", first, second))
end) == "completed")

assert(task.scope(ctx, function(scope)
    local child = process.spawn(ctx, scope, {"/usr/bin/true"})
    assert(child.wait().success)
end) == "completed")
print("follow-up completed")
