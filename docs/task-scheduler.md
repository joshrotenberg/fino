# Scoped tasks

A plain Luau script can use `@fino/task` with the CLI or a caller-owned VM. `task.scope(ctx, body)` runs the body and its scheduled work, then returns `"completed"` or `"cancelled"`. The scope's tasks share the VM and run cooperatively.

```luau
local task = require("@fino/task")
local status = task.scope(ctx, function(scope)
    scope.spawn(function()
        print("spawned")
        scope.wait(0.01)
        print("resumed")
    end)
    scope.defer(function()
        print("deferred")
    end)
end)
```

- `spawn(callback)` starts the callback immediately and returns when it first waits or finishes. `defer(callback)` queues the callback for the next scheduler turn. `delay(seconds, callback)` queues it for a deadline. Equal deadlines run in insertion order.
- `wait(seconds?)` yields the current task and returns the elapsed time in seconds when it resumes. An omitted duration queues the continuation for the next turn.
- Each scheduled callback has a `cancel()` handle. It closes queued or suspended work and returns whether it cancelled anything. `scope.cancel()` requests cancellation of everything owned by the scope. The current callback can return or yield with `wait()`, and the scheduler rejects new work in that scope.
- An uncaught callback error aborts the scope and closes pending work. Errors from an immediate `spawn` can be caught by its caller. A later scope starts with a new queue in the same VM. The CLI's task clock uses the same interrupt handle as the runner and reports Ctrl-C through the existing evaluation interruption path.

## Test with a host clock

`fino::standard_context` supplies a monotonic clock in `ctx.task`. A Rust host can supply the same two functions. `now()` returns non-negative seconds on a monotonic timeline and `wait_until(deadline)` waits or advances to that point. Both functions may raise an error to interrupt the scope. The scheduler's ordering stays the same with either clock.

```sh
cargo run --locked -p fino -- crates/fino/examples/task-scope.luau
cargo test --locked -p fino --test task_scheduler
```

The fixture cancels a running scope with sleeping work and a queued timer. A second scope runs past both original deadlines. The fake host advances directly to times 1, 2, 3 and 5, so the test checks ordering and cleanup without wall-clock sleeps. [Runnable fixture](../crates/fino/examples/task-scope.luau) · [Fake clock and host interrupt tests](../crates/fino/tests/task_scheduler.rs)

The standard host also gives each scope a Rust resource owner. It runs cleanup after the Luau scheduler returns or unwinds. A custom clock can continue to use timers with just its clock functions. [Scope-owned child handles](live-child.md)
