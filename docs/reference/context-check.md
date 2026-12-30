<!-- Generated from crates/fino/reference/context-check.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# context-check

Holds the check that the standard modules use to report a call without the script context.

```luau
local context_check = require("@fino/context-check")
```

## context_check.check

```luau
context_check.check(
    ctx: unknown,
    capability: string,
    name: string,
    optional: boolean?,
): ()
```
