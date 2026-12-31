--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

local function readLine(read: (number?) -> string?): string
    local bytes: {string} = {}
    while true do
        local byte = assert(read(1), "expected a complete terminal line")
        if byte == "\n" then
            return (table.concat(bytes):gsub("\r$", ""))
        end
        table.insert(bytes, byte)
    end
end

local saved: process.Pty? = nil
local first = task.scope(ctx, function(scope)
    scope.delay(5, function()
        error("terminal exchange stalled")
    end)
    local terminal = process.spawn_pty(ctx, scope, {"/bin/sh", "-c", [=[
        set -eu
        test -t 0 && test -t 1 && test -t 2 || exit 2
        /bin/stty -echo </dev/tty
        printf '%s:%s\n' "$FINO_PTY_PROMPT" "$(/bin/stty size </dev/tty)"
        IFS= read -r reply
        printf 'reply:%s\n' "$reply" >&2
        printf 'resized:%s\n' "$(/bin/stty size </dev/tty)"
        IFS= read -r ignored
    ]=]}, {rows = 19, columns = 67, env = {FINO_PTY_PROMPT = "ready"}})
    saved = terminal
    assert(readLine(terminal.read) == "ready:19 67")
    print("live " .. terminal.pid)
    terminal.resize(37, 101)
    terminal.write("hello terminal\n")
    assert(readLine(terminal.read) == "reply:hello terminal")
    assert(readLine(terminal.read) == "resized:37 101")
    print("terminal resized to 37 101")
    assert(scope.cancel())
end)
assert(first == "cancelled")
local ok, errorValue = pcall(assert(saved).read, 1)
assert(not ok and string.find(tostring(errorValue), "scope is closed", 1, true))
print("terminal scope cancelled")

local second = task.scope(ctx, function(scope)
    local timer = scope.delay(5, function()
        error("terminal interrupt stalled")
    end)
    local terminal = process.spawn_pty(ctx, scope, {"/bin/sh", "-c", [=[
        set -eu
        /bin/stty -echo isig intr '^C' </dev/tty
        trap 'printf "interrupted\n"; exit 7' INT
        printf 'ready\n'
        # A shell runs a trap between commands. If Ctrl-C arrived just
        # before a `read` blocked, the trap would not run until input came.
        # Short sleeps let it run soon.
        while :; do
            /bin/sleep 0.1 || :
        done
    ]=]})
    assert(readLine(terminal.read) == "ready")
    terminal.write(string.char(3))
    assert(readLine(terminal.read) == "interrupted")
    assert(terminal.read() == nil)
    assert(terminal.wait().status == 7)
    assert(timer.cancel())
end)
assert(second == "completed")
print("follow-up terminal handled Ctrl-C with status 7")
