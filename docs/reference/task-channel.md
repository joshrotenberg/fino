<!-- Generated from crates/fino/reference/task-channel.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# task-channel

Holds the channel that `@fino/task` exports as `task.channel`. Use `@fino/task` instead.

```luau
local task_channel = require("@fino/task-channel")
```

## task_channel.open

```luau
task_channel.open<T>(scope: task.Scope): task.Channel<T>
```
