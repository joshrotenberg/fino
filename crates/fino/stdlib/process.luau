--!strict
local task = require("@fino/task-types")

export type Args = {string}
export type StreamMode = "capture" | "inherit"
export type RunOptions = {
    cwd: string?,
    env: {[string]: string | false}?,
    input: string?,
    ["max-output"]: number?,
    ["timeout-ms"]: number?,
    stdout: StreamMode?,
    stderr: StreamMode?,
}
export type RunResult = {
    success: boolean,
    status: number,
    signal: number?,
    stdout: string?,
    stderr: string?,
    ["stdin-bytes"]: number,
    ["stdin-complete"]: boolean,
}
export type Context = {
    read process: {read run: (Args, RunOptions?) -> RunResult},
}

export type SpawnOptions = {
    cwd: string?,
    env: {[string]: string | false}?,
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
type LivePipes = {
    read pid: number,
    read signal: ((SignalName) -> boolean)?,
    read try_write: (data: string, offset: number) -> number,
    read close_stdin: () -> (),
    read try_read_stdout: Reader,
    read try_read_stderr: Reader,
    read try_wait: () -> ExitStatus?,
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

local POLL_INTERVAL = 0.005

local function run(ctx: Context, argv: Args, options: RunOptions?): RunResult
    return ctx.process.run(argv, options)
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
    return run(ctx, shellArgv(source, args), options)
end

local function childHandle(scope: task.Scope, pipes: LivePipes): Child
    local function read(pipe: Reader, size: number?): string?
        scope.resource_owner()
        while true do
            local chunk = pipe(size)
            if chunk ~= nil then
                return if #chunk == 0 then nil else chunk
            end
            scope.wait(POLL_INTERVAL)
        end
    end

    return table.freeze({
        pid = pipes.pid,
        signal = function(name)
            scope.resource_owner()
            local signal = assert(pipes.signal, "process provider does not support signals")
            return signal(name)
        end,
        write = function(data: string)
            scope.resource_owner()
            local offset = 0
            while offset < #data do
                local written = pipes.try_write(data, offset)
                offset += written
                if offset < #data then
                    scope.wait(if written == 0 then POLL_INTERVAL else 0)
                end
            end
        end,
        close_stdin = function()
            scope.resource_owner()
            pipes.close_stdin()
        end,
        read_stdout = function(size)
            return read(pipes.try_read_stdout, size)
        end,
        read_stderr = function(size)
            return read(pipes.try_read_stderr, size)
        end,
        wait = function(): ExitStatus
            scope.resource_owner()
            while true do
                local status = pipes.try_wait()
                if status ~= nil then
                    return status
                end
                scope.wait(POLL_INTERVAL)
            end
        end,
    })
end

local function spawn(ctx: SpawnContext, scope: task.Scope, argv: Args, options: SpawnOptions?): Child
    return childHandle(scope, ctx.process.spawn(scope.resource_owner(), argv, options))
end

local function spawnShell(ctx: SpawnContext, scope: task.Scope, source: string, args: Args?, options: SpawnOptions?): Child
    return spawn(ctx, scope, shellArgv(source, args), options)
end

local function pipeline(ctx: PipelineContext, scope: task.Scope, stages: {Args}, options: SpawnOptions?): Pipeline
    local children: {Child} = {}
    local pids: {number} = {}
    for index, pipes in ctx.process.pipeline(scope.resource_owner(), stages, options) do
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

return {run = run, shell = shell, spawn = spawn, spawn_shell = spawnShell, pipeline = pipeline}
