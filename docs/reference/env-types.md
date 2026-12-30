<!-- Generated from crates/fino/reference/env-types.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# env-types

Holds the context type for `@fino/env`. It has no functions.

```luau
local env_types = require("@fino/env-types")
```

## Types

### type Context

```luau
type Context = {read env: {get: (string) -> string?, read names: (() -> {string})?}}
```

The [env](env.md) page describes the types that its functions use.
