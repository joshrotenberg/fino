--!strict
local task = require("@fino/task")
local check = require("@fino/context-check").check

export type Args = {string}
export type StreamMode = "capture" | "inherit"
export type RunOptions = {
    cwd: string?,
    env: {[string]: string | false}?,
    grace: number?,
    input: string?,
    max_output: number?,
    on_limit: ("raise" | "return")?,
    timeout: number?,
    stdout: StreamMode?,
    stderr: StreamMode?,
}
export type RunResult = {
    success: boolean,
    status: number,
    signal: number?,
    stdout: string?,
    stderr: string?,
    stdin_bytes: number,
    stdin_complete: boolean,
    stopped_by: ("timeout" | "max_output")?,
}
export type Context = {
    read process: {read run: (Args, RunOptions?) -> RunResult},
}

export type SpawnOptions = {
    cwd: string?,
    env: {[string]: string | false}?,
    grace: number?,
}
export type ExitStatus = {
    success: boolean,
    status: number,
    signal: number?,
}
export type SignalName = "HUP" | "INT" | "QUIT" | "KILL" | "TERM" | "USR1" | "USR2" | "STOP" | "CONT"
export type Child = {
    read pid: number,
    read signal: (SignalName) -> boolean,
    read write: (data: string) -> (),
    read close_stdin: () -> (),
    read read_stdout: (size: number?) -> string?,
    read read_stderr: (size: number?) -> string?,
    read wait: () -> ExitStatus,
}

type Reader = (size: number?) -> string?
type Writer = (data: string, offset: number) -> number
-- A provider answers each `try_*` call without blocking. Beside one it may
-- name a host event that fires when the call is worth repeating. The task
-- then sleeps until that event, and otherwise it polls on a timer.
type Event = unknown
type LiveControl = {
    read pid: number,
    read signal: ((SignalName) -> boolean)?,
    read try_wait: () -> ExitStatus?,
    read exited: Event?,
}
export type LivePipes = LiveControl & {
    read try_write: Writer,
    read close_stdin: () -> (),
    read try_read_stdout: Reader,
    read try_read_stderr: Reader,
    read stdin_ready: Event?,
    read stdout_ready: Event?,
    read stderr_ready: Event?,
}
export type SpawnContext = {
    read process: {read spawn: (owner: unknown, Args, SpawnOptions?) -> LivePipes},
}
export type PipelineContext = {
    read process: {read pipeline: (owner: unknown, {Args}, SpawnOptions?) -> {LivePipes}},
}
export type Pipeline = {
    read pids: {number},
    read signal: (stage: number, SignalName) -> boolean,
    read write: (data: string) -> (),
    read close_stdin: () -> (),
    read read_stdout: Reader,
    read read_stderr: (stage: number, size: number?) -> string?,
    read wait: () -> {ExitStatus},
}
export type PtyOptions = {
    cwd: string?,
    env: {[string]: string | false}?,
    grace: number?,
    rows: number?,
    columns: number?,
}
export type Pty = {
    read pid: number,
    read signal: (SignalName) -> boolean,
    read write: (data: string) -> (),
    read read: Reader,
    read resize: (rows: number, columns: number) -> (),
    read wait: () -> ExitStatus,
}
type LivePty = LiveControl & {
    read try_write: Writer,
    read try_read: Reader,
    read readable: Event?,
    read writable: Event?,
    read resize: (rows: number, columns: number) -> (),
}
export type PtyContext = {
    read process: {read spawn_pty: ((owner: unknown, Args, PtyOptions?) -> LivePty)?},
}
export type ExitContext = {
    read process: {read exit: ((status: number, message: string?) -> never)?},
}
export type IdentityContext = {
    read process: {
        read id: (() -> number)?,
        read parent_id: (() -> number?)?,
        read alive: ((pid: number) -> boolean)?,
    },
}

-- A program that a task waits for. `poll` answers with the result once there
-- is one. `cancel` stops the program and answers whether it is gone. Both are
-- called again when `ready` fires.
type Running = {
    read poll: () -> RunResult?,
    read cancel: () -> boolean,
    read ready: Event,
}
type Run = (Args, RunOptions?) -> RunResult
-- `begin_run` returns nothing when the caller has to use `run`. A host needs
-- to supply only `run`, so `Context` does not name the other.
type RunProvider = {
    read run: Run,
    read begin_run: ((owner: unknown, run: Run, Args, RunOptions?) -> Running?)?,
}

local POLL_INTERVAL = 0.005

-- `abandon` runs if the task is cancelled while it waits for the event.
local function park(scope: task.Scope, event: Event?, abandon: (() -> ())?)
    if event == nil then
        scope.wait(POLL_INTERVAL)
    else
        -- The scheduler takes a host event in place of a duration.
        (scope.wait :: any)(event, abandon)
    end
end

local function runIn(scope: task.Scope, running: Running): RunResult
    local function abandon()
        if running.cancel() then
            return
        end
        -- The program may still use its grace period. This keeps the scope open
        -- until the program is gone. A scope that is closing takes no task, and
        -- stops the program itself.
        pcall(scope.spawn, function()
            while not running.cancel() do
                park(scope, running.ready)
            end
        end)
    end
    while true do
        local result = running.poll()
        if result ~= nil then
            return result
        end
        park(scope, running.ready, abandon)
    end
end

local function run(ctx: Context, argv: Args, options: RunOptions?): RunResult
    check(ctx, "process", "process.run")
    local start = assert(ctx.process.run, "process provider does not support process.run")
    local provider: RunProvider = ctx.process :: any
    -- A task lets the scope's other tasks run while it waits. It cannot do so
    -- from a callback of native code, such as the body of `task.with_timeout`.
    local scope = task.current_scope()
    if scope ~= nil and coroutine.isyieldable() then
        local begin = provider.begin_run
        -- A cancelled scope and one without a host owner cannot own a program.
        local owned, owner = pcall(scope.resource_owner)
        local running = if begin ~= nil and owned then begin(owner, start, argv, options) else nil
        if running ~= nil then
            return runIn(scope, running)
        end
    end
    return start(argv, options)
end

local function shellArgv(source: string, args: Args?): Args
    assert(type(source) == "string", "shell source must be a string")
    local argv = {"/bin/sh", "-c", source, "fino-sh"}
    if args == nil then
        return argv
    end

    local message = "shell arguments must be a dense string sequence"
    assert(type(args) == "table", message)
    local length = rawlen(args)
    local count = 0
    for index, value in next, args do
        assert(type(index) == "number" and index >= 1 and index <= length and index % 1 == 0, message)
        assert(type(value) == "string", message)
        argv[4 + index] = value
        count += 1
    end
    assert(count == length, message)
    return argv
end

local function shell(ctx: Context, source: string, args: Args?, options: RunOptions?): RunResult
    check(ctx, "process", "process.shell")
    return run(ctx, shellArgv(source, args), options)
end

local function readLive(scope: task.Scope, read: Reader, size: number?, ready: Event?): string?
    scope.resource_owner()
    while true do
        local chunk = read(size)
        if chunk ~= nil then
            return if #chunk == 0 then nil else chunk
        end
        park(scope, ready)
    end
end

local function writeLive(scope: task.Scope, write: Writer, data: string, ready: Event?)
    scope.resource_owner()
    local offset = 0
    while offset < #data do
        local written = write(data, offset)
        offset += written
        if offset < #data then
            if written == 0 then
                park(scope, ready)
            else
                scope.wait(0)
            end
        end
    end
end

local function signalLive(scope: task.Scope, control: LiveControl, name: SignalName): boolean
    scope.resource_owner()
    local signal = assert(control.signal, "process provider does not support signals")
    return signal(name)
end

local function waitLive(scope: task.Scope, control: LiveControl): ExitStatus
    scope.resource_owner()
    while true do
        local status = control.try_wait()
        if status ~= nil then
            return status
        end
        park(scope, control.exited)
    end
end

local function childHandle(scope: task.Scope, pipes: LivePipes): Child
    return table.freeze({
        pid = pipes.pid,
        signal = function(name)
            return signalLive(scope, pipes, name)
        end,
        write = function(data: string)
            writeLive(scope, pipes.try_write, data, pipes.stdin_ready)
        end,
        close_stdin = function()
            scope.resource_owner()
            pipes.close_stdin()
        end,
        read_stdout = function(size)
            return readLive(scope, pipes.try_read_stdout, size, pipes.stdout_ready)
        end,
        read_stderr = function(size)
            return readLive(scope, pipes.try_read_stderr, size, pipes.stderr_ready)
        end,
        wait = function(): ExitStatus
            return waitLive(scope, pipes)
        end,
    })
end

local function spawn(ctx: SpawnContext, scope: task.Scope, argv: Args, options: SpawnOptions?): Child
    check(ctx, "process", "process.spawn")
    local start = assert(ctx.process.spawn, "process provider does not support process.spawn")
    return childHandle(scope, start(scope.resource_owner(), argv, options))
end

local function spawnShell(ctx: SpawnContext, scope: task.Scope, source: string, args: Args?, options: SpawnOptions?): Child
    check(ctx, "process", "process.spawn_shell")
    return spawn(ctx, scope, shellArgv(source, args), options)
end

local function pipeline(ctx: PipelineContext, scope: task.Scope, stages: {Args}, options: SpawnOptions?): Pipeline
    check(ctx, "process", "process.pipeline")
    local start = assert(ctx.process.pipeline, "process provider does not support process.pipeline")
    local children: {Child} = {}
    local pids: {number} = {}
    for index, pipes in start(scope.resource_owner(), stages, options) do
        children[index] = childHandle(scope, pipes)
        pids[index] = pipes.pid
    end
    local first = children[1]
    local last = children[#children]
    local function stageChild(stage: number): Child
        assert(type(stage) == "number" and stage % 1 == 0 and stage >= 1 and stage <= #children,
            "pipeline stage index is out of range")
        return children[stage]
    end
    return table.freeze({
        pids = table.freeze(pids),
        signal = function(stage, name)
            return stageChild(stage).signal(name)
        end,
        write = first.write,
        close_stdin = first.close_stdin,
        read_stdout = last.read_stdout,
        read_stderr = function(stage, size)
            return stageChild(stage).read_stderr(size)
        end,
        wait = function(): {ExitStatus}
            local statuses: {ExitStatus} = {}
            for index, child in children do
                statuses[index] = child.wait()
            end
            return statuses
        end,
    })
end

local function spawnPty(ctx: PtyContext, scope: task.Scope, argv: Args, options: PtyOptions?): Pty
    check(ctx, "process", "process.spawn_pty")
    local open = assert(ctx.process.spawn_pty, "process provider does not support pseudoterminals")
    local terminal = open(scope.resource_owner(), argv, options)
    return table.freeze({
        pid = terminal.pid,
        signal = function(name)
            return signalLive(scope, terminal, name)
        end,
        write = function(data)
            writeLive(scope, terminal.try_write, data, terminal.writable)
        end,
        read = function(size)
            return readLive(scope, terminal.try_read, size, terminal.readable)
        end,
        resize = function(rows, columns)
            scope.resource_owner()
            terminal.resize(rows, columns)
        end,
        wait = function()
            return waitLive(scope, terminal)
        end,
    })
end

-- End the script with a status from 0 to 255. A message goes to stderr as one line, without a
-- traceback. Task scopes, open files and databases close first. The caller does not get control
-- back, and pcall does not stop it: the code after that pcall does not run either.
local function exit(ctx: ExitContext, status: number, message: string?): never
    check(ctx, "process", "process.exit")
    local leave = assert(ctx.process.exit, "process provider does not support exit")
    return leave(status, message)
end

-- The process id of the program running this script. In an embedded VM, that is the host.
local function id(ctx: IdentityContext): number
    check(ctx, "process", "process.id")
    local lookup = assert(ctx.process.id, "process provider does not support process id lookup")
    return lookup()
end

-- The process id of the parent. It is nil when the parent is outside this process's PID namespace.
-- After the parent exits, the system assigns another one. Raises an unsupported error on Windows.
local function parentId(ctx: IdentityContext): number?
    check(ctx, "process", "process.parent_id")
    local lookup = assert(ctx.process.parent_id, "process provider does not support parent process lookup")
    return lookup()
end

-- Whether a process with this id exists now, including one of another user. The system reuses ids,
-- so true does not prove that it is the process you saw earlier. An exited child counts as alive
-- until its parent reaps it. A pid that is not a positive whole number in the system's range raises
-- an error. Raises an unsupported error on Windows.
local function alive(ctx: IdentityContext, pid: number): boolean
    check(ctx, "process", "process.alive")
    local lookup = assert(ctx.process.alive, "process provider does not support process liveness lookup")
    return lookup(pid)
end

return {
    run = run, shell = shell, spawn = spawn, spawn_shell = spawnShell, pipeline = pipeline, spawn_pty = spawnPty,
    id = id, parent_id = parentId, alive = alive, exit = exit,
}
