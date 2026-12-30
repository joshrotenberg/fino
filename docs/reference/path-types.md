<!-- Generated from crates/fino/reference/path-types.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# path-types

Holds the context types for `@fino/path`. It has no functions.

```luau
local path_types = require("@fino/path-types")
```

## Types

### type Context

```luau
type Context = {path: {join: (string, string) -> string}}
```

### type NormalizeContext

```luau
type NormalizeContext = {path: {normalize: (string) -> string}}
```

### type BasenameContext

```luau
type BasenameContext = {path: {basename: (string) -> string?}}
```

### type DirnameContext

```luau
type DirnameContext = {path: {dirname: (string) -> string}}
```

The [path](path.md) page describes the types that its functions use.
