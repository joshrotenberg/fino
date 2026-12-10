--!strict
-- Static signatures for the host-granted native capture adapter.
export type ExecStdioKind = "default"
export type ExecStdioOptions = {
    stdin: (string | buffer)?,
    stdout: ExecStdioKind?,
    stderr: ExecStdioKind?,
}
export type ExecOptions = {
    cwd: string?,
    env: {[string]: string}?,
    stdio: (ExecStdioKind | ExecStdioOptions)?,
}
export type ExecResult = {
    ok: boolean,
    code: number,
    stdout: string,
    stderr: string,
}

local function exec(_program: string, _args: {string}?, _options: ExecOptions?): ExecResult
    error("native process module")
end

return {exec = exec}
