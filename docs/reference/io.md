<!-- Generated from crates/fino/reference/io.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# io

Read standard input and write standard output and standard error.

```luau
local io = require("@fino/io")
```

- [`io.read`](#ioread)
- [`io.read_line`](#ioread_line)
- [`io.write`](#iowrite)
- [`io.write_line`](#iowrite_line)
- [`io.write_error`](#iowrite_error)
- [`io.write_error_line`](#iowrite_error_line)

## io.read

```luau
io.read(ctx: ByteInputContext, maxBytes: number): string?
```

Not described yet.

## io.read_line

```luau
io.read_line(ctx: InputContext): string?
```

Not described yet.

## io.write

```luau
io.write(ctx: WriteContext, text: string): ()
```

Not described yet.

## io.write_line

```luau
io.write_line(ctx: OutputContext, text: string): ()
```

Not described yet.

## io.write_error

```luau
io.write_error(ctx: ErrorWriteContext, text: string): ()
```

Not described yet.

## io.write_error_line

```luau
io.write_error_line(ctx: ErrorContext, text: string): ()
```

Not described yet.

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `ByteInputContext`: `ctx.io.read`
- `InputContext`: `ctx.io.read_line`
- `WriteContext`: `ctx.io.write`
- `OutputContext`: `ctx.io.write_line`
- `ErrorWriteContext`: `ctx.io.write_error`
- `ErrorContext`: `ctx.io.write_error_line`
