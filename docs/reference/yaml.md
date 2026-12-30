<!-- Generated from crates/fino/reference/yaml.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# yaml

Read YAML documents.

```luau
local yaml = require("@fino/yaml")
```

- [`yaml.decode`](#yamldecode)
- [`yaml.null`](#yamlnull)
- Types: [`Value`](#type-value), [`Null`](#type-null), [`Mapping`](#type-mapping)

## yaml.decode

```luau
yaml.decode(arg1: string): Value
```

Not described yet.

## yaml.null

```luau
yaml.null: Null
```

Not described yet.

## Types

### type Value

```luau
type Value = boolean | number | string | Null | {Value} | Mapping
```

Not described yet.

Type name in a script: `yaml.Value`.

### type Null

Not described yet.

Type name in a script: `yaml.Null`.

- `read kind: "null"`

### type Mapping

```luau
type Mapping = {[string]: Value?}
```

Not described yet.

Type name in a script: `yaml.Mapping`.
