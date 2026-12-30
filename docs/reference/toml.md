<!-- Generated from crates/fino/reference/toml.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# toml

Read and write TOML documents.

```luau
local toml = require("@fino/toml")
```

- [`toml.decode`](#tomldecode)
- [`toml.encode`](#tomlencode)
- [`toml.array`](#tomlarray)
- [`toml.datetime`](#tomldatetime)
- Types: [`Document`](#type-document), [`Value`](#type-value), [`Input`](#type-input), [`InputValue`](#type-inputvalue), [`DateTime`](#type-datetime)

## toml.decode

```luau
toml.decode(arg1: string): Document
```

Not described yet.

## toml.encode

```luau
toml.encode(arg1: Input): string
```

Not described yet.

## toml.array

```luau
toml.array<T>(arg1: {T}?): {T}
```

Not described yet.

## toml.datetime

```luau
toml.datetime(arg1: string): DateTime
```

Not described yet.

## Types

### type Document

```luau
type Document = {[string]: Value?}
```

Not described yet.

Type name in a script: `toml.Document`.

### type Value

```luau
type Value = boolean | number | string | {Value} | Document
```

Not described yet.

Type name in a script: `toml.Value`.

### type Input

```luau
type Input = {read [string]: InputValue?}
```

Not described yet.

Type name in a script: `toml.Input`.

### type InputValue

```luau
type InputValue =
    | boolean
    | number
    | string
    | DateTime
    | {read [number]: InputValue}
    | Input
```

Not described yet.

Type name in a script: `toml.InputValue`.

### type DateTime

Not described yet.

Type name in a script: `toml.DateTime`.

- `read text: string`
