--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

local data = [=[literal $(printf substituted); *]=]
local result = process.shell(ctx, [=[
    printf '%s' "$1" | /bin/cat
    printf '%s/%s/%s' "$FINO_FIXTURE" "$#" "$2" >&2
    exit 7
]=], {data, ""}, {env = {FINO_FIXTURE = "capture"}})
assert(result.stdout == data and result.stderr == "capture/2/" and result.status == 7)
print("capture preserved both arguments")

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

local first = task.scope(ctx, function(scope)
    local safety = scope.delay(5, function()
        error("shell handshake stalled")
    end)
    local child = process.spawn_shell(ctx, scope, [=[
        printf 'ready:%s\n' "$1"
        printf 'ready:stderr\n' >&2
        IFS= read -r reply
        printf 'reply:%s\n' "$reply"
        exec /bin/sleep 30
    ]=], {data})
    assert(readLine(child.read_stdout) == "ready:" .. data)
    assert(readLine(child.read_stderr) == "ready:stderr")
    print("live " .. tostring(child.pid))
    child.write("hello shell\n")
    child.close_stdin()
    assert(readLine(child.read_stdout) == "reply:hello shell")
    assert(safety.cancel())
    scope.delay(0.02, function()
        assert(scope.cancel())
    end)
    child.wait()
    error("shell exited before the scope deadline")
end)
assert(first == "cancelled")
print("timeout settled")

local second = task.scope(ctx, function(scope)
    local safety = scope.delay(5, function()
        error("follow-up shell stalled")
    end)
    local child = process.spawn_shell(ctx, scope, [=[printf '%s\n' "$1"; exit 3]=], {"next shell"})
    assert(readLine(child.read_stdout) == "next shell")
    assert(child.wait().status == 3)
    assert(safety.cancel())
end)
assert(second == "completed")
print("follow-up completed")
