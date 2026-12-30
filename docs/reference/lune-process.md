<!-- Generated from crates/fino/reference/lune-process.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# @lune/process

Run programs with the function names that the Lune runtime uses, for scripts written for Lune.

```luau
local process = require("@lune/process")
```

Only one function of Lune's `@lune/process` exists here: `exec`. The names `os`, `arch`, `endianness`, `args`, `cwd`, `env`, `exit` and `create` are missing. `fino check` reports a use of them in a strict script, and at run time they are `nil`. Lune is compared at version 0.11.2.

In new code use `@fino/process`, which has time limits, larger output limits and programs that keep running. It also takes the place of `create`, with `process.spawn`. The arguments of the script come from `host.arguments(...)`, and `@fino/env` reads environment variables.

`exec` needs Unix. On Windows it raises an error.

- [`process.exec`](#processexec): Runs a program, waits for it to exit and returns its output.
- Types: [`ExecOptions`](#type-execoptions), [`ExecResult`](#type-execresult), [`ExecStdioOptions`](#type-execstdiooptions)

## process.exec

```luau
process.exec(program: string, args: {string}?, options: ExecOptions?): ExecResult
```

Runs a program, waits for it to exit and returns its output. `program` is looked up in `PATH` when it has no slash. `args` is an array of strings. No shell reads them. The program gets empty standard input unless `options.stdio.stdin` is set. A program that exits with a failure is a normal result with `ok` set to `false`.

Raises when the program cannot start or when an argument or option is not supported. The errors from running it start with `ctx.process.run`, and [`process.run`](process.md) describes them.

These points differ from Lune:

- The `shell` option raises. Run the shell yourself, as in `exec("sh", {"-c", "ls | wc -l"})`.
- Output is always captured. The `stdio` kinds `"inherit"`, `"forward"` and `"none"` raise, and only `"default"` is accepted.
- An unknown option raises. Lune ignores it.
- `cwd` does not replace a leading `~` with the home directory.
- Standard output and standard error together can have at most 1 MiB. More raises and the output is lost. `stdin` can have at most 16 MiB.
- A background process that keeps the output open after the program has exited raises an error. Lune waits until the output closes.
- When a signal ended the program, `ok` is `true` and `code` is 0. Lune does the same only when the program wrote nothing to standard error, and otherwise gives `ok = false` and `code = 1`. Use `process.run` to detect a signal.
- While the program runs, other tasks in the script wait. In Lune, other threads continue.

Example (Unix only, because `exec` raises an error on Windows):

```luau
--!strict
-- fino: script
local process = require("@lune/process")

local sorted = process.exec("sort", {}, {stdio = {stdin = "pear\napple\n"}})
print(sorted.ok, sorted.code)
print(sorted.stdout)

local greeting = process.exec("sh", {"-c", 'echo "hello $NAME"; exit 3'}, {env = {NAME = "Ada"}})
print(greeting.ok, greeting.code, greeting.stdout)

local ok, message = pcall(function()
    return process.exec("no-such-program")
end)
print(ok, string.find(tostring(message), "No such file or directory", 1, true) ~= nil)
```

Output:

```text
true	0
apple
pear

false	3	hello Ada

false	true
```

## Types

### type ExecOptions

Options for `exec`. An unknown key raises an error.

Type name in a script: `process.ExecOptions`.

- `cwd: string?`: the working directory of the program. Default: the working directory of the script.
- `env: {[string]: string}?`: environment variables to add or change. The names and values must be strings. Everything else is inherited.
- `stdio: ("default" | ExecStdioOptions)?`: `"default"`, or a table with the standard input. Default `"default"`.

### type ExecResult

How a program ended and what it wrote.

Type name in a script: `process.ExecResult`.

- `ok: boolean`: `true` when `code` is 0.
- `code: number`: the exit status, or 0 when a signal ended the program.
- `stdout: string`: everything the program wrote to standard output.
- `stderr: string`: everything the program wrote to standard error.

### type ExecStdioOptions

Standard input for a program. The other two fields exist for scripts that set them to their default.

Type name in a script: `process.ExecStdioOptions`.

- `stdin: (string | buffer)?`: the bytes to send, as a string or a buffer. Default: empty.
- `stdout: "default"?`: only `"default"`, which captures the output.
- `stderr: "default"?`: only `"default"`, which captures the output.

## Short type names

The signatures on this page write these types out in full.

- `process.ExecStdioKind` = `"default"`
