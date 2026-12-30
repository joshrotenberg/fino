<!-- Generated from crates/fino/reference/fs-walk.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# fs-walk

Holds the directory walker behind `fs.walk`. Use `fs.walk` from `@fino/fs`, and require this module only to name the `Entry` type.

```luau
local fs_walk = require("@fino/fs-walk")
```

## fs_walk.walk

```luau
fs_walk.walk(
    ctx: Context,
    list: (fs.ListingContext, string) -> {fs.Entry},
    root: string,
    maxDepth: number?,
): (() -> Entry?)
```

## Types

### type Context

```luau
type Context = fs.ListingContext & path.Context
```

### type Entry

```luau
type Entry = {path: string, name: string, kind: fs.Kind, depth: number}
```

### type Depth

```luau
type Depth = number?
```

The [fs](fs.md) page describes the types that its functions use.
