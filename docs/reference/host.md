<!-- Generated from crates/fino/reference/host.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# host

Give a script typed access to its context and command-line arguments.

```luau
local host = require("@fino/host")
```

- [`host.arguments`](#hostarguments)

## host.arguments

```luau
host.arguments(ctx: Context, argv: {string}): (Context, {string})
```

Not described yet.

## Short type names

The signatures on this page write these types out in full.

- `host.Args` = `{string}`

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `Context`: `ctx.env.get`, `ctx.env.names`, `ctx.fs.read`, `ctx.fs.read_bounded`, `ctx.fs.write`, `ctx.fs.write_new`, `ctx.fs.remove_file`, `ctx.fs.symlink`, `ctx.fs.read_link`, `ctx.fs.hard_link`, `ctx.fs.copy_file`, `ctx.fs.copy_dir`, `ctx.fs.move_file`, `ctx.fs.mkdir`, `ctx.fs.rmdir`, `ctx.fs.metadata`, `ctx.fs.list`, `ctx.fs.glob`, `ctx.fs.watch`, `ctx.fs.temp_dir`, `ctx.fs.temp_file`, `ctx.http.request`, `ctx.http.listen`, `ctx.http.websocket`, `ctx.http.listen_websocket`, `ctx.io.read`, `ctx.io.read_line`, `ctx.io.write_line`, `ctx.io.write`, `ctx.io.write_error_line`, `ctx.io.write_error`, `ctx.path.join`, `ctx.path.normalize`, `ctx.path.basename`, `ctx.path.dirname`, `ctx.process.run`, `ctx.process.spawn`, `ctx.process.pipeline`, `ctx.process.spawn_pty`, `ctx.process.exit`, `ctx.process.id`, `ctx.process.parent_id`, `ctx.process.alive`, `ctx.sqlite.with_open`, `ctx.sqlite.with_snapshot`, `ctx.sqlite.with_read_only`, `ctx.sqlite.with_owned_file`, `ctx.sqlite.failure`, `ctx.task.now`, `ctx.task.wait_until`, `ctx.task.with_resources`, `ctx.task.with_timeout`, `ctx.task.events`, `ctx.tcp.connect`, `ctx.tcp.listen`
