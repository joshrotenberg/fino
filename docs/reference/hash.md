<!-- Generated from crates/fino/reference/hash.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# hash

Compute SHA-256 digests.

```luau
local hash = require("@fino/hash")
```

SHA-256 is the only algorithm. The module hashes one whole string of up to 16 MiB. There is no streaming form, so it cannot hash larger data in parts.

- [`hash.sha256`](#hashsha256)

## hash.sha256

```luau
hash.sha256(bytes: string): string
```

Not described yet.
