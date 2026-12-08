--!strict
export type Args = {string}
export type ProcessResult = {status: number, stdout: string, stderr: string}
export type Process = {run: (Args, {cwd: string}) -> ProcessResult}
export type Context = {process: Process}
return {}
