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
export type Child = {
    read pid: number,
    read write: (data: string) -> (),
    read close_stdin: () -> (),
    read read_stdout: (size: number?) -> string?,
    read read_stderr: (size: number?) -> string?,
    read wait: () -> ExitStatus,
}

type Reader = (size: number?) -> string?
type LivePipes = {
    read pid: number,
    read try_write: (data: string, offset: number) -> number,
    read close_stdin: () -> (),
    read try_read_stdout: Reader,
    read try_read_stderr: Reader,
    read try_wait: () -> ExitStatus?,
}
export type SpawnContext = {
    read process: {read spawn: (owner: unknown, Args, SpawnOptions?) -> LivePipes},
}

local POLL_INTERVAL = 0.005

local function run(ctx: Context, argv: Args, options: RunOptions?): RunResult
    return ctx.process.run(argv, options)
end

local function spawn(ctx: SpawnContext, scope: task.Scope, argv: Args, options: SpawnOptions?): Child
    local pipes = ctx.process.spawn(scope.resource_owner(), argv, options)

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

return {run = run, spawn = spawn}
