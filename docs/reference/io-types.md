<!-- Generated from crates/fino/reference/io-types.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# io-types

Holds the context types for `@fino/io`. It has no functions.

```luau
local io_types = require("@fino/io-types")
```

## Types

### type ByteInputContext

```luau
type ByteInputContext = {
    read io: {
        read read: ((maxBytes: number) -> string?)?,
        read read_all: ((maxBytes: number) -> string)?,
    },
}
```

### type InputContext

```luau
type InputContext = {read io: {read_line: () -> string?}}
```

### type OutputContext

```luau
type OutputContext = {read io: {write_line: (string) -> ()}}
```

### type WriteContext

```luau
type WriteContext = {read io: {write: (string) -> ()}}
```

### type ErrorContext

```luau
type ErrorContext = {read io: {write_error_line: (string) -> ()}}
```

### type ErrorWriteContext

```luau
type ErrorWriteContext = {read io: {write_error: (string) -> ()}}
```

The [io](io.md) page describes the types that its functions use.
