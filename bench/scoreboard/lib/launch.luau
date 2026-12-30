--!strict
-- Run one program and capture what it prints.
--
-- `@fino/process` has two ways to run a program. `run` stops one that prints
-- more than its limit, and has no partial output when the time is up; a
-- benchmark that fails in a loop needs the opposite on both counts. So this
-- module uses `spawn`: it keeps the first OUTPUT_LIMIT bytes, reads and drops
-- the rest, and stops a program that runs too long with TERM, then KILL.
local guard = require("./guard")
local io = require("@fino/io")
local process = require("@fino/process")
local system = require("./system")
local task = require("@fino/task")
local text = require("./text")

local OUTPUT_LIMIT = 4 * 1024 * 1024 -- bytes of a program's output that are kept
local STOP_GRACE = 2 -- seconds between TERM and KILL
local DRAIN = 5 -- seconds a finished program's output pipe may stay open

-- One pipe for both output streams, as a terminal has, and no input. `exec`
-- leaves no shell behind: the child is the program itself.
local MERGED = 'exec "$@" 2>&1 </dev/null'

-- Linux can divide the processors between sessions before it divides them
-- between processes (sched_autogroup). Fino starts every child in the
-- harness's session, so a server and the client that loads it would get one
-- share together on a machine that is busy with other work. This runs a program
-- in a session of its own. It is then outside the process group that the
-- harness stops, so the kernel is asked to kill it when its shell ends.
local OWN_SESSION = [[
setsid setpriv --pdeathsig KILL "$@" &
wait "$!"
]]

local function own_session(argv: {string}): {string}
    return table.move(argv, 1, #argv, 5, {"sh", "-c", OWN_SESSION, "sh"})
end

export type Outcome = {
    status: string, -- "ok", "failed" or "timeout"
    reason: string,
    values: {[string]: string},
    output: string,
}

-- The run a program belongs to. `scrub` has directory prefixes removed from
-- recorded messages, and `guard` hears which process groups are running so
-- that it can stop them when the harness is killed.
export type Launcher = {ctx: system.Context, scrub: {string}, guard: guard.Guard?}

local function log(ctx: system.Context, message: string)
    io.write_error_line(ctx, `[scoreboard] {message}`)
end

local function scrubbed(launcher: Launcher, output: string): string
    for _, prefix in launcher.scrub do
        output = table.concat(output:split(prefix))
    end
    return output
end

-- A program's output as one line for a failure message.
local function tail(launcher: Launcher, output: string, limit: number?): string
    return text.excerpt(scrubbed(launcher, output), limit or 300)
end

-- The shell does nothing until the harness sends it a line. That comes after
-- the guard knows its group, so a harness that is killed in between leaves no
-- program: the pipe closes and the shell ends.
local WAIT = "read -r go || exit\n"

-- Run `body` with a child that a line of shell starts. The child's process
-- group is stopped when `body` returns.
local function with_child(launcher: Launcher, source: string, argv: {string}, options: process.SpawnOptions?,
    body: (task.Scope, process.Child) -> ())
    local group = 0
    local ok, failure = pcall(task.scope, launcher.ctx, function(scope: task.Scope)
        local child = process.spawn_shell(launcher.ctx, scope, WAIT .. source, argv, options)
        group = child.pid
        if launcher.guard ~= nil then
            launcher.guard.started(group)
        end
        child.write("\n")
        child.close_stdin()
        body(scope, child)
        scope.cancel()
    end)
    if launcher.guard ~= nil and group ~= 0 then
        launcher.guard.ended(group)
    end
    if not ok then
        error(failure, 0)
    end
end

-- Send TERM, then KILL when the program is still there after a grace.
local function stop(scope: task.Scope, child: process.Child, ended: () -> boolean)
    for _, name in {"TERM", "KILL"} :: {process.SignalName} do
        if ended() then
            return
        end
        child.signal(name)
        local waited = 0
        while waited < STOP_GRACE and not ended() do
            waited += scope.wait(0.01)
        end
    end
end

export type Captured = {
    exit: number, -- the exit status, or minus the signal that ended the program
    timed_out: boolean,
    kept: string, -- the first OUTPUT_LIMIT bytes, as valid UTF-8 without colours
    size: number, -- bytes printed
}

local function exit_code(status: process.ExitStatus): number
    return if status.signal then -status.signal else status.status
end

local function capture(launcher: Launcher, argv: {string}, timeout: number?, options: process.SpawnOptions?): Captured
    local chunks: {string} = {}
    local size = 0
    local timed_out = false
    local exit = 0
    with_child(launcher, MERGED, argv, options, function(scope, child)
        local ended, drained = false, false
        scope.spawn(function()
            for chunk in child.read_stdout do
                if size < OUTPUT_LIMIT then
                    table.insert(chunks, chunk:sub(1, OUTPUT_LIMIT - size))
                end
                size += #chunk
            end
            drained = true
        end)
        if timeout ~= nil then
            scope.delay(timeout, function()
                if not ended then
                    timed_out = true
                    stop(scope, child, function() return ended end)
                end
            end)
        end
        exit = exit_code(child.wait())
        ended = true
        -- A process the program left behind can hold the pipe open.
        local waited = 0
        while not drained and waited < DRAIN do
            waited += scope.wait(0.005)
        end
    end)
    return {
        exit = exit,
        timed_out = timed_out,
        kept = text.strip_ansi(text.valid_utf8(table.concat(chunks))),
        size = size,
    }
end

-- The output for a failure message. When output was dropped, the kept part
-- ends mid-stream, so only its start is quoted.
local function said(launcher: Launcher, result: Captured, limit: number): string
    if result.size <= OUTPUT_LIMIT then
        return tail(launcher, result.kept, limit)
    end
    local start = text.first_characters(result.kept, limit * 2 // 3)
    return `{tail(launcher, start, limit)} … ({text.grouped(result.size)} bytes of output; only the start was kept)`
end

-- The `key=value` words of a program's output.
local function parse_values(output: string): {[string]: string}
    local values: {[string]: string} = {}
    for word in output:gmatch("%S+") do
        local key, value = word:match("^([%l_]+)=(.+)$")
        if key ~= nil and value ~= nil then
            values[key] = value
        end
    end
    return values
end

local function failed(reason: string, output: string?): Outcome
    return {status = "failed", reason = reason, values = {}, output = output or ""}
end

-- Run one program to completion and parse what it printed.
local function run(launcher: Launcher, argv: {string}, timeout: number, options: process.SpawnOptions?): Outcome
    local result = capture(launcher, argv, timeout, options)
    if result.timed_out then
        local printed = said(launcher, result, 200)
        local reason = `no result within {string.format("%g", timeout)} s`
        return {
            status = "timeout",
            reason = if printed == "" then reason else `{reason}; it printed: {printed}`,
            values = {},
            output = "",
        }
    elseif result.exit ~= 0 then
        return failed(`exit {result.exit}: {said(launcher, result, 300)}`, result.kept)
    end
    return {status = "ok", reason = "", values = parse_values(result.kept), output = result.kept}
end

return {
    OUTPUT_LIMIT = OUTPUT_LIMIT, own_session = own_session, log = log, tail = tail, with_child = with_child, stop = stop, exit_code = exit_code,
    capture = capture, parse_values = parse_values, failed = failed, run = run,
}
