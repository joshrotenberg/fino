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
- `task.channel(scope)` hands values from one task to another, and its `next(timeout?, accept?)` waits for one with a limit and a filter. [task.channel](reference/task.md#taskchannel)
- An uncaught callback error aborts the scope and closes pending work. Errors from an immediate `spawn` can be caught by its caller. A raised table leaves `task.scope` and `task.with_timeout` as the same table. A later scope starts with a new queue in the same VM. The CLI's task clock uses the same interrupt handle as the runner and reports Ctrl-C through the existing evaluation interruption path.

## Test with a host clock

`fino::standard_context` supplies a monotonic clock in `ctx.task`. A Rust host can supply the same two functions. `now()` returns non-negative seconds on a monotonic timeline and `wait_until(deadline)` waits or advances to that point. Both functions may raise an error to interrupt the scope. The scheduler's ordering stays the same with either clock.

<!-- sample: checkout -->

```sh
cargo run --locked -p fino -- crates/fino/examples/task-scope.luau
cargo test --locked -p fino --test task_scheduler
```

The fixture cancels a running scope with sleeping work and a queued timer. A second scope runs past both original deadlines. The fake host advances directly to times 1, 2, 3 and 5, so the test checks ordering and cleanup without wall-clock sleeps. [Runnable fixture](../crates/fino/examples/task-scope.luau) · [Fake clock and host interrupt tests](../crates/fino/tests/task_scheduler.rs)

A scope keeps its timers in deadline order and its runnable tasks in a queue, so the cost of resuming a task does not grow with the number of tasks that are waiting.

The queues and the loop that resumes tasks are native code. A task costs its coroutine and a small record, and its `cancel()` handle only when the caller of `spawn`, `defer` or `delay` uses the result. The scheduler looks `now`, `wait_until` and the `events` functions of a custom clock up each time it calls them. [Scheduler core](../crates/fino/src/task_scheduler.rs) · [Comparison with the earlier Luau scheduler on random programs](../crates/fino/tests/task_differential.rs)

What the functions of a custom clock may do:

- `wait_until` and `events.wait` may yield, to whatever runs the script in a coroutine.
- `events.disarm`, `events.pass` and the cleanup of a cancelled task run in the coroutine that calls `cancel()`. In a task they may call `scope.wait`, and the task that is being cancelled stays as it was until they return. If it ran on in the meantime, `cancel()` applies to whatever it waits for by then. If they raise, the task is not cancelled, and `cancel()` can be called again.
- `now` and `events.arm` must return without yielding, and must not use a channel of the scope. A yield in them raises `attempt to yield across metamethod/C-call boundary`, and `scope.wait` in them raises an error too.
- `events.wait` must return how many slots it stored, as a number.

A task that `spawn` starts runs on the native stack of its caller. Luau allows about 200 levels of tasks that spawn one another and then raises `C stack overflow`. Each `pcall(scope.spawn, callback)` or `xpcall(scope.spawn, handler, callback)` counts twice, so such calls nest about 100 levels deep. `pcall(function() scope.spawn(callback) end)` counts once.

The standard host also gives each scope a Rust resource owner. It runs cleanup after the Luau scheduler returns or unwinds. A custom clock can continue to use timers with just its clock functions. [Scope-owned child handles](live-child.md)

## Waiting without polling

The standard clock runs one event loop per VM thread. While no task is due, the scope sleeps in the operating system until its next deadline, an operation deadline, or an event from a provider. A sleeping script or an idle server uses no CPU, and a timer fires within a fraction of a millisecond of its deadline.

Providers wake tasks through host events. `@fino/http`, `@fino/tcp`, `@fino/process` and `@fino/fs-watch` call a provider's `poll_*` and `try_*` functions, which never block. When a call has nothing yet, the module waits for the event the provider names beside it (a readable socket, a child's exit, a queued request) and repeats the call. A provider that names no event, such as a fake in a test, is polled every 5 ms as before.

A custom clock opts in by supplying `events` next to `now` and `wait_until`. Its `arm(owner, event, slot)` registers a waiting task and reports whether the event already fired, `disarm` and `pass` undo that for a cancelled task, and `wait(owner, deadline?, fired)` blocks until the deadline or until events fire, storing their slots in `fired`. Without `events`, tasks that wait on a provider event are resumed by a 5 ms timer through `wait_until`. [Clock types](../crates/fino/stdlib/task-types.luau)

On Linux a child's exit is an event. On other Unix systems `wait()` polls for the exit every 5 ms and `process.run` in a task every 10 ms, and pipes and sockets are events everywhere on Unix. On Unix, `InterruptHandle::request()` from another thread or a signal handler ends a scope's sleep at once, as an operation deadline does, and a sleeping scope makes no periodic check. On other systems, or when the system has no descriptor left for the watch, a sleeping scope notices the request within 50 ms.

The loop holds three descriptors per VM thread, and a watched interrupt handle holds two more plus one per clock. If the system refuses the loop its poller, scopes on that thread still run: timers sleep in 5 ms steps, providers are polled as they were before the loop existed, and `http.listen` reports the error. A scope that began that way keeps its 5 ms steps, and turns the loop on each of them once the system grants one, so a provider opened later is still served. [Readiness tests](../crates/fino/tests/readiness.rs) · [Interrupts and deadlines while a script waits](../crates/fino/tests/interrupt_wake.rs)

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

The Rust boundary is `InterruptHandle::run_until(Instant, body)`. Deadlines are cooperative. Fino's providers check expiry while waiting, and embedders can install the handle's VM hook to deliver the error in CPU-bound Luau. The hook leaves the VM's interrupt callback unset, so busy Luau pays nothing for a deadline that has not expired. A timer thread sets the callback at the deadline, and `InterruptHandle::request` sets it from any thread or signal handler. A script may be asleep in its event loop instead, so both also end that sleep: the timer wakes the loop of the deadline's thread, and on Unix a request writes one byte to a descriptor the loop watches. A script's `process.exit` sets the callback as well, until the operation ends. `request` uses atomics and that one non-blocking write, takes no lock, allocates nothing and preserves `errno`. After an expiry the hook allows time for error unwinding and raises the error again when a callback catches it and continues. A caught interrupt is raised again by the next request. An expired operation also rejects a successful return, except from a body that read script input in time and returns before the error has been raised, because the input would be lost. Providers can use `InterruptHandle::active_deadline()` on the evaluation thread when choosing their own wait limits. [Runnable CLI and REPL fixture](../crates/fino/examples/shared-deadline.luau) · [Deadline and cleanup tests](../crates/fino/tests/shared_deadline.rs)
