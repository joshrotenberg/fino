<!-- Generated from crates/fino/reference/path.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# path

Join, normalize and split file paths as text, without touching the disk.

```luau
local path = require("@fino/path")
```

- [`path.join`](#pathjoin)
- [`path.normalize`](#pathnormalize)
- [`path.basename`](#pathbasename)
- [`path.dirname`](#pathdirname)

## path.join

```luau
path.join(ctx: Context, base: string, child: string): string
```

Not described yet.

## path.normalize

```luau
path.normalize(ctx: NormalizeContext, value: string): string
```

Not described yet.

## path.basename

```luau
path.basename(ctx: BasenameContext, value: string): string?
```

Not described yet.

## path.dirname

```luau
path.dirname(ctx: DirnameContext, value: string): string
```

Not described yet.

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `Context`: `ctx.path.join`
- `NormalizeContext`: `ctx.path.normalize`
- `BasenameContext`: `ctx.path.basename`
- `DirnameContext`: `ctx.path.dirname`
