<!-- Generated from crates/fino/reference/lune-process.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# @lune/process

Run programs with the function names that the Lune runtime uses, for scripts written for Lune.

```luau
local process = require("@lune/process")
```

- [`process.exec`](#processexec)
- Types: [`ExecOptions`](#type-execoptions), [`ExecResult`](#type-execresult), [`ExecStdioOptions`](#type-execstdiooptions)

## process.exec

```luau
process.exec(program: string, args: {string}?, options: ExecOptions?): ExecResult
```

Not described yet.

## Types

### type ExecOptions

Not described yet.

Type name in a script: `process.ExecOptions`.

- `cwd: string?`
- `env: {[string]: string}?`
- `stdio: ("default" | ExecStdioOptions)?`

### type ExecResult

Not described yet.

Type name in a script: `process.ExecResult`.

- `ok: boolean`
- `code: number`
- `stdout: string`
- `stderr: string`

### type ExecStdioOptions

Not described yet.

Type name in a script: `process.ExecStdioOptions`.

- `stdin: (string | buffer)?`
- `stdout: "default"?`
- `stderr: "default"?`

## Short type names

The signatures on this page write these types out in full.

- `process.ExecStdioKind` = `"default"`
