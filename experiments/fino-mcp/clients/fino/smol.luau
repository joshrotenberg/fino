--!strict
export type Options =
    {read image: string, read target: "local"?, read network: boolean?}
    | {read pack: string, read target: "local"?, read network: boolean?}
export type Output = {exit_code: number, stdout: string, stderr: string}
export type Machine = {
    name: string,
    copy_in: (host: string, guest: string) -> (),
    write_file: (guest: string, data: string) -> (),
    exec: (argv: {string}) -> Output,
}
export type Context = {smol: {with_machine: <T>(Options, (Machine) -> T) -> T}}

local function with_machine<T>(ctx: Context, options: Options, use: (Machine) -> T): T
    return ctx.smol.with_machine(options, use)
end

return {with_machine = with_machine}
