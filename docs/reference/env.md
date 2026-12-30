<!-- Generated from crates/fino/reference/env.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# env

Read environment variables.

```luau
local env = require("@fino/env")
```

A script can read variables by name and list their names. It cannot change its own. To give a program other variables, use the `env` option of `process.run` or `process.spawn`.

- [`env.get`](#envget)
- [`env.names`](#envnames)

## env.get

```luau
env.get(ctx: Context, name: string): string?
```

Not described yet.

## env.names

```luau
env.names(ctx: Context): {string}
```

Not described yet.

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `Context`: `ctx.env.get`, `ctx.env.names`
