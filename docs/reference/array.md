<!-- Generated from crates/fino/reference/array.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# array

Map, filter, group and sort arrays without changing the input.

```luau
local array = require("@fino/array")
```

- [`array.map`](#arraymap)
- [`array.filter`](#arrayfilter)
- [`array.group_by`](#arraygroup_by)
- [`array.sort`](#arraysort)

## array.map

```luau
array.map<T, U>(f: (T) -> U, values: {T}): {U}
```

Not described yet.

## array.filter

```luau
array.filter<T>(predicate: (T) -> unknown, values: {T}): {T}
```

Not described yet.

## array.group_by

```luau
array.group_by<T, K>(keyFor: (T) -> K, values: {T}): {[K]: {T}}
```

Not described yet.

## array.sort

```luau
array.sort<T>(before: (T, T) -> boolean, values: {T}): {T}
```

Not described yet.
