--!strict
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

local function run(ctx: Context, argv: Args, options: RunOptions?): RunResult
    return ctx.process.run(argv, options)
end

return {run = run}
