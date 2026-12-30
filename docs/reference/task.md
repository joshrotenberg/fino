<!-- Generated from crates/fino/reference/task.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# task

Run concurrent tasks, wait, and set deadlines.

```luau
local task = require("@fino/task")
```

- [`task.scope`](#taskscope)
- [`task.with_timeout`](#taskwith_timeout)
- [`task.current_scope`](#taskcurrent_scope)
- Types: [`Scope`](#type-scope), [`Handle`](#type-handle)

## task.scope

```luau
task.scope(ctx: Context, body: (Scope) -> ()): "completed" | "cancelled"
```

Not described yet.

## task.with_timeout

```luau
task.with_timeout<R...>(ctx: Context, seconds: number, body: () -> R...): R...
```

Not described yet.

## task.current_scope

```luau
task.current_scope(): Scope?
```

Not described yet.

## Types

### type Scope

Not described yet.

Type name in a script: `task.Scope`.

- `read Scope.spawn(arg1: () -> ()): Handle`
- `read Scope.defer(arg1: () -> ()): Handle`
- `read Scope.delay(seconds: number, arg2: () -> ()): Handle`
- `read Scope.wait(seconds: number?): number`
- `read Scope.cancel(): boolean`
- `read Scope.resource_owner(): unknown`

### type Handle

Not described yet.

Type name in a script: `task.Handle`.

- `read Handle.cancel(): boolean`

## Short type names

The signatures on this page write these types out in full.

- `task.Status` = `"completed" | "cancelled"`

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `Context`: `ctx.task.now`, `ctx.task.wait_until`, `ctx.task.with_resources`, `ctx.task.with_timeout`, `ctx.task.events`
