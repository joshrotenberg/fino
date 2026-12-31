<!-- Generated from crates/fino/reference/task-types.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# task-types

Holds the types that `@fino/task` uses. It has no functions. Scripts can name `Scope`, `Handle`, `Context` and `Status` through `@fino/task`.

```luau
local task_types = require("@fino/task-types")
```

## Types

### type Status

```luau
type Status = "completed" | "cancelled"
```

### type Handle

```luau
type Handle = {read cancel: () -> boolean}
```

### type Scope

```luau
type Scope = {
    read spawn: (() -> ()) -> Handle,
    read defer: (() -> ()) -> Handle,
    read delay: (seconds: number, () -> ()) -> Handle,
    read wait: (seconds: number?) -> number,
    read cancel: () -> boolean,
    read resource_owner: () -> unknown,
}
```

### type Channel

```luau
type Channel<T> = {
    read send: (value: T) -> (),
    read next: (timeout: number?, accept: ((T) -> boolean)?) -> (T?, ("timeout" | "closed")?),
    read close: () -> (),
}
```

### type Events

```luau
type Events = {
    read arm: (owner: unknown, event: unknown, slot: number) -> boolean,
    read disarm: (owner: unknown, event: unknown, slot: number) -> (),
    read pass: (event: unknown) -> (),
    read wait: (owner: unknown, deadline: number?, fired: {number}) -> number,
}
```

### type Clock

```luau
type Clock = {
    read now: () -> number,
    read wait_until: (deadline: number) -> (),
    read with_resources: (((unknown) -> "completed" | "cancelled") -> "completed" | "cancelled")?,
    read with_timeout: (<R...>(seconds: number, callback: () -> R...) -> R...)?,
    read events: Events?,
}
```

### type Context

```luau
type Context = {read task: Clock}
```

The [task](task.md) page describes the types that its functions use.
