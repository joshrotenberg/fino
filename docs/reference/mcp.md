<!-- Generated from crates/fino/reference/mcp.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# mcp

Call tools on Model Context Protocol servers.

```luau
local mcp = require("@fino/mcp")
```

This module needs a `fino` that was built with the `mcp` feature, and the `--mcp` option in front of the script.

- [`mcp.with_stdio`](#mcpwith_stdio)
- [`mcp.with_http`](#mcpwith_http)
- [`mcp.failure`](#mcpfailure)
- Types: [`Options`](#type-options), [`Client`](#type-client), [`Settings`](#type-settings), [`Tool`](#type-tool), [`Result`](#type-result), [`Progress`](#type-progress), [`Failure`](#type-failure)

## mcp.with_stdio

```luau
mcp.with_stdio<T>(
    ctx: Context,
    options: Options,
    use: (Client) -> T,
    settings: Settings?,
): T
```

Not described yet.

## mcp.with_http

```luau
mcp.with_http<T>(
    ctx: HttpContext,
    url: string,
    use: (Client) -> T,
    settings: Settings?,
): T
```

Not described yet.

## mcp.failure

```luau
mcp.failure(
    ctx: {read mcp: {read failure: ((unknown) -> Failure?)?}},
    err: unknown,
): Failure?
```

Not described yet.

## Types

### type Options

Not described yet.

Type name in a script: `mcp.Options`.

- `command: string`
- `args: {string}`

### type Client

Not described yet.

Type name in a script: `mcp.Client`.

- `Client.list_tools(): {Tool}`
- `Client.call_tool(arg1: string, arg2: {[string]: unknown}): Result`

### type Settings

Not described yet.

Type name in a script: `mcp.Settings`.

- `read timeout_ms: number?`
- `read on_progress: ((Progress) -> ())?`

### type Tool

Not described yet.

Type name in a script: `mcp.Tool`.

- `name: string`
- `description: string?`
- `inputSchema: {[string]: unknown}`
- `outputSchema: {[string]: unknown}?`

### type Result

Not described yet.

Type name in a script: `mcp.Result`.

- `isError: boolean?`
- `structuredContent: {[string]: unknown}?`
- `content: {{[string]: unknown}}`

### type Progress

Not described yet.

Type name in a script: `mcp.Progress`.

- `progressToken: string | number`
- `progress: number`
- `total: number?`
- `message: string?`

### type Failure

Not described yet.

Type name in a script: `mcp.Failure`.

- `kind: "connect" | "transport" | "protocol" | "timeout" | "deadline" | "interrupted" | "invalid" | "runtime" | "busy"`
- `code: number?`
- `message: string`

## Short type names

The signatures on this page write these types out in full.

- `mcp.Args` = `{string}`

## Context types

`host.Context`, the type of `ctx` from `host.arguments(...)`, has no `mcp` field. `fino --mcp` adds it when the script runs.

These types need it. A strict script names one with a cast, such as `ctx :: mcp.Context`.

- `Context`: `ctx.mcp.with_stdio`, `ctx.mcp.failure`
- `HttpContext`: `ctx.mcp.with_http`, `ctx.mcp.failure`
