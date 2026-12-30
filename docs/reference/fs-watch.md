<!-- Generated from crates/fino/reference/fs-watch.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# fs-watch

Holds the directory watcher that `@fino/fs` exports as `fs.watch`. Use `@fino/fs` instead.

```luau
local fs_watch = require("@fino/fs-watch")
```

## fs_watch.watch

```luau
fs_watch.watch(
    ctx: fs.WatchContext,
    scope: task.Scope,
    directory: string,
    recursive: boolean?,
): Watch
```

## Types

### type Watch

```luau
type Watch = {read poll: () -> boolean, read next: () -> ()}
```

The [fs](fs.md) page describes the types that its functions use.
