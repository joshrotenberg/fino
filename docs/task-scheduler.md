# Scoped tasks

A plain Luau script can use `@fino/task` with the CLI or a caller-owned VM. `task.scope(ctx, body)` runs the body and its scheduled work, then returns `"completed"` or `"cancelled"`. The scope's tasks share the VM and run cooperatively.

<!-- sample: wrap=ctx -->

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
- An uncaught callback error aborts the scope and closes pending work. Errors from an immediate `spawn` can be caught by its caller. A raised table leaves `task.scope` and `task.with_timeout` as the same table. A later scope starts with a new queue in the same VM. The CLI's task clock uses the same interrupt handle as the runner and reports Ctrl-C through the existing evaluation interruption path.

## Test with a host clock

`fino::standard_context` supplies a monotonic clock in `ctx.task`. A Rust host can supply the same two functions. `now()` returns non-negative seconds on a monotonic timeline and `wait_until(deadline)` waits or advances to that point. Both functions may raise an error to interrupt the scope. The scheduler's ordering stays the same with either clock.

<!-- sample: checkout -->

```sh
cargo run --locked -p fino -- crates/fino/examples/task-scope.luau
cargo test --locked -p fino --test task_scheduler
```

The fixture cancels a running scope with sleeping work and a queued timer. A second scope runs past both original deadlines. The fake host advances directly to times 1, 2, 3 and 5, so the test checks ordering and cleanup without wall-clock sleeps. [Runnable fixture](../crates/fino/examples/task-scope.luau) · [Fake clock and host interrupt tests](../crates/fino/tests/task_scheduler.rs)

The standard host also gives each scope a Rust resource owner. It runs cleanup after the Luau scheduler returns or unwinds. A custom clock can continue to use timers with just its clock functions. [Scope-owned child handles](live-child.md)

## Operation deadlines

`task.with_timeout(ctx, seconds, body)` applies a monotonic deadline to a synchronous callback and returns its values. Nested calls use the earliest deadline. A zero duration expires before the body runs. To time work that yields through `scope.wait`, place the deadline around the task scope.

<!-- before
local process = require("@fino/process")
local task = require("@fino/task")
-->
<!-- sample: wrap=ctx fails=1 -->

```luau
task.with_timeout(ctx, 2, function()
    return task.scope(ctx, function(scope)
        local child = process.spawn(ctx, scope, {"/bin/sleep", "10"})
        child.wait()
    end)
end)
```

<!-- sample: stderr -->

```text
evaluation deadline exceeded
...
```

The standard host checks the deadline during Luau execution, scheduler waits, and process I/O. On Unix the CLI and REPL also check it during script input waits. Expiry raises `evaluation deadline exceeded`. Wrap a task scope with the deadline to release that scope's resources before the error reaches the caller. A per-command `process.run` timeout set with `timeout` carries that process's partial captured output.

The Rust boundary is `InterruptHandle::run_until(Instant, body)`. Deadlines are cooperative. Fino's providers check expiry while waiting, and embedders can install the handle's VM hook to deliver the error in CPU-bound Luau. The hook leaves the VM's interrupt callback unset, so busy Luau pays nothing for a deadline that has not expired. A timer thread sets the callback at the deadline, and `InterruptHandle::request` sets it from any thread or signal handler using atomics only. A script's `process.exit` sets it as well, until the operation ends. After an expiry the hook allows time for error unwinding and raises the error again when a callback catches it and continues. A caught interrupt is raised again by the next request. An expired operation also rejects a successful return. Providers can use `InterruptHandle::active_deadline()` on the evaluation thread when choosing their own wait limits. [Runnable CLI and REPL fixture](../crates/fino/examples/shared-deadline.luau) · [Deadline and cleanup tests](../crates/fino/tests/shared_deadline.rs)
