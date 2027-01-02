<!-- Generated from crates/fino/reference/task.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# task

Run concurrent tasks, wait, and set deadlines.

```luau
local task = require("@fino/task")
```

To sleep, open a scope and call its `wait` function. The time is in seconds: `task.scope(ctx, function(scope) scope.wait(0.5) end)` sleeps for half a second. There is no global `wait` or `sleep`.

All tasks share one thread and take turns. A task runs until it waits or finishes, and only then can another task run. `scope.wait` gives the others a turn. So do the functions that take a `scope` and have to wait, such as `http.request`, and the functions of what they return, such as `child.wait` and `watch.next`. `http.fetch`, `process.run` and `process.shell` take no `scope` and give the others a turn too, when the task calls them directly. Inside `task.with_timeout` called from the task, or in a coroutine that the task made, the other tasks wait until they return. Everything else keeps every other task waiting until it returns: `io.read`, `io.read_line`, `io.read_all`, the functions in `fs`, a long calculation, and a `task.scope` inside another scope.

Fino has no clean-up callbacks. What a scope owns, such as a child process, a connection or a temporary directory, is released when the scope ends, also after an error, a cancellation, a deadline, Ctrl-C or `SIGTERM`. `scope.defer` is not a clean-up function: it starts a task on the next turn.

For clean-up of your own, put `pcall` around `task.scope` and write the clean-up after it. Code inside a task is not a safe place, because a cancelled task stops at its `wait` and never continues, even inside `pcall`. What the clean-up can use depends on what stopped the work:

- After an error or a cancelled scope, everything works.
- After a deadline, everything works outside the `task.with_timeout` call. Inside it, many functions raise the deadline error again, including `fs.remove_file`, `process.run` and a wait in a new `task.scope`.
- After a Ctrl-C that the script caught, on Unix: `print`, `io.write` and the functions in `fs` work, so the script can remove its own files, and `task.with_timeout` runs, so it can bound that work. A loop that catches the error of every `fs` call therefore goes on. These raise `evaluation interrupted` each time: `process.run` and everything else that starts a program, every wait, that of a `watch.next` with nothing to return included, reading script input, `time.now` and `ctx.task.now`, functions that check for an interruption while they compute, such as `json` and `sqlite`, and, in a script that runs from source, `require` of a module that is not loaded yet.
- After `SIGTERM` on Unix, nothing of the script runs any more, code after `pcall` included. Only what scopes own is released.

The functions in `fs` follow one rule, also when they are called again. Each raises a Ctrl-C that the script has not seen yet, and the expired deadline of a `task.with_timeout` around it. Otherwise it works. `fs.read_bounded`, `fs.list`, `fs.glob` and `fs.copy_dir` also check while they work, and the others finish what they started.

A script that is killed with `SIGKILL` does no clean-up. Its temporary files stay. On macOS and Linux its child processes are stopped.

- [`task.scope`](#taskscope): Calls `body` with a new `Scope`, waits until the body and every task in the scope have finished, and returns `"completed"`.
- [`task.with_timeout`](#taskwith_timeout): Calls `body` and returns what it returns, but raises `evaluation deadline exceeded` when `seconds` run out first.
- [`task.current_scope`](#taskcurrent_scope): Returns the scope of the task that is running, or `nil` outside a scope.
- [`task.channel`](#taskchannel): Creates a channel, a queue that hands values from one task to another in the order they were sent.
- Types: [`Scope`](#type-scope), [`Handle`](#type-handle), [`Channel`](#type-channel)

## task.scope

```luau
task.scope(ctx: Context, body: (Scope) -> ()): "completed" | "cancelled"
```

Calls `body` with a new `Scope`, waits until the body and every task in the scope have finished, and returns `"completed"`. It returns `"cancelled"` when `scope.cancel` was called. When it returns, nothing from the scope is still running and everything it owned is released, the newest first.

The body is a task itself, so it can wait. It returns no value. Store results in a local variable outside the scope, as the example does.

An error that a task does not catch closes all other tasks in the scope, and `task.scope` raises it. The error can be a wrapped value: use `tostring` to read its message. A table passed to `error` does not come out as that table.

A scope inside another scope stops the tasks of the outer one until it ends. Its own tasks cannot call `wait` on the outer scope.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

-- Sleep.
task.scope(ctx, function(scope)
    scope.wait(0.05)
end)
print("slept")

-- Run two tasks at the same time and collect their results.
local lengths: {[string]: number} = {}
local status = task.scope(ctx, function(scope)
    for _, word in {"one", "three"} do
        scope.spawn(function()
            print("start", word)
            scope.wait(0.01)
            lengths[word] = #word
        end)
    end
end)
print(status, lengths.one, lengths.three)
```

Output:

```text
slept
start	one
start	three
completed	3	5
```

Clean-up after a failure goes behind `pcall`:

Example:

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

fs.write(ctx, "job.lock", "")
local ok, problem = pcall(function()
    task.scope(ctx, function(scope)
        scope.wait(0.01)
        fs.read(ctx, "missing.txt")
    end)
end)
fs.remove_file(ctx, "job.lock")

print(ok, string.find(tostring(problem), "missing.txt", 1, true) ~= nil)
print(fs.metadata(ctx, "job.lock"))
```

Output:

```text
false	true
nil
```

To bound the clean-up, put `task.with_timeout` around it. It also runs after a caught Ctrl-C:

Example:

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

fs.write(ctx, "job.lock", "")
local ok, problem = pcall(function()
    error("backup failed", 0)
end)
task.with_timeout(ctx, 2, function()
    fs.remove_file(ctx, "job.lock")
end)
print(ok, problem)
print(fs.metadata(ctx, "job.lock"))
```

Output:

```text
false	backup failed
nil
```

## task.with_timeout

```luau
task.with_timeout<R...>(ctx: Context, seconds: number, body: () -> R...): R...
```

Calls `body` and returns what it returns, but raises `evaluation deadline exceeded` when `seconds` run out first. The limit covers waiting in a scope, child processes, `process.run`, reading standard input and Luau code that is still calculating. With 0 seconds the body does not run. Raises when `seconds` is negative or not finite.

The body cannot catch the deadline and go on. If it uses `pcall` and returns normally after the time is up, `task.with_timeout` still raises. The exception is a body that has read input with `@fino/io` in time: it can still return after the limit, so that the input is not lost. A long native call can make that much later. Inside another `task.with_timeout`, the earlier of the two deadlines counts.

Put it around `task.scope`, not inside. Inside a scope, `body` cannot call `wait` on that scope, and the other tasks stop until it returns.

An operation that does not check the deadline runs to its end first. On Windows, this includes reading standard input.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

local ok, message = pcall(function()
    task.with_timeout(ctx, 0.05, function()
        task.scope(ctx, function(scope)
            scope.wait(60)
        end)
    end)
end)
print(ok, message)

local answer = task.with_timeout(ctx, 30, function()
    return 6 * 7
end)
print(answer)
```

Output:

```text
false	evaluation deadline exceeded
42
```

## task.current_scope

```luau
task.current_scope(): Scope?
```

Returns the scope of the task that is running, or `nil` outside a scope. In nested scopes it returns the inner one. It also returns `nil` inside a coroutine that the task created with `coroutine.create` or `coroutine.wrap`. Most scripts pass `scope` as an argument and do not need this function.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

local function pause(seconds: number)
    local scope = task.current_scope()
    if scope ~= nil then
        scope.wait(seconds)
    else
        task.scope(ctx, function(own)
            own.wait(seconds)
        end)
    end
end

pause(0.01)
print(task.current_scope())
task.scope(ctx, function(scope)
    pause(0.01)
    print(task.current_scope() == scope)
end)
```

Output:

```text
nil
true
```

## task.channel

```luau
task.channel<T>(scope: Scope): Channel<T>
```

Creates a channel, a queue that hands values from one task to another in the order they were sent. A task that waits for a value uses no CPU.

Pass the scope whose tasks receive from it. Any code can send. A task of a scope inside that one can send too, but the receiver only continues when the inner scope has ended. Name the type of the values between `<<` and `>>` when you create it. Without it, the checker takes any value to `send` and knows nothing about what `next` returns.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.scope(ctx, function(scope)
    local lines = task.channel<<string>>(scope)
    scope.spawn(function()
        for _, line in {"first", "second"} do
            scope.wait(0.01)
            lines.send(line)
        end
        lines.close()
    end)

    while true do
        local line, reason = lines.next()
        if line == nil then
            print(reason)
            break
        end
        print(line)
    end
end)
```

Output:

```text
first
second
closed
```

Wait for one kind of value, with a limit:

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

type Event = {name: string, detail: string}

task.scope(ctx, function(scope)
    local events = task.channel<<Event>>(scope)
    scope.spawn(function()
        events.send({name = "output", detail = "building"})
        scope.wait(0.01)
        events.send({name = "exit", detail = "0"})
    end)

    local function is(name: string): (Event) -> boolean
        return function(event)
            return event.name == name
        end
    end
    local exit = events.next(5, is("exit"))
    if exit ~= nil then
        print("exit", exit.detail)
    end
    print(events.next(0.05, is("exit")))

    -- The event that the filter refused is still there.
    local output = events.next(0)
    if output ~= nil then
        print("output", output.detail)
    end
end)
```

Output:

```text
exit	0
nil	timeout
output	building
```

## Types

### type Scope

What `task.scope` passes to its body. Its functions are called with a dot. After the scope ends or is cancelled, starting a task raises `task scope is closed`.

Type name in a script: `task.Scope`.

- `read Scope.spawn(callback: () -> ()): Handle`: starts a task and runs it at once, until it first waits or finishes. Then `spawn` returns and the caller goes on. An error before the first wait is raised by `spawn` itself, where the caller can catch it. A later error ends the scope.
- `read Scope.defer(callback: () -> ()): Handle`: starts a task on the next turn, after the current task waits or finishes. It does not run at the end of the scope.
- `read Scope.delay(seconds: number, callback: () -> ()): Handle`: starts a task after `seconds`. The scope stays open until then, unless the task is cancelled. Raises when `seconds` is negative or not finite. Tasks that are due at the same time run in the order in which they were scheduled.
- `read Scope.wait(seconds: number?): number`: lets other tasks run, continues after at least `seconds`, and returns the seconds that passed. Default 0, which gives the others one turn. Raises when `seconds` is negative or not finite, and when the caller is not a task of this scope. It does not work in a coroutine that the task made itself, or inside `task.with_timeout` called from the task.
- `read Scope.cancel(): boolean`: asks the scope to end and returns `true`, or returns `false` when it was already cancelled or has ended. Waiting tasks never continue. The task that called it runs on until it waits or finishes.
- `read Scope.resource_owner(): unknown`: returns the value that ties a resource to this scope. Modules such as `@fino/process` use it, and scripts do not need it. Raises when the scope is closed and when the caller is not a task of this scope.

### type Handle

A started task, from `spawn`, `defer` or `delay` of a `Scope`. It gives no result and cannot be waited for: `task.scope` waits for all tasks.

Type name in a script: `task.Handle`.

- `read Handle.cancel(): boolean`: stops a task that is waiting or has not started, and returns `true`. The rest of the task never runs. Returns `false` when the task has finished, was already cancelled, or is running now.

Example:

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

local status = task.scope(ctx, function(scope)
    local reminder = scope.delay(60, function()
        print("this is never printed")
    end)
    scope.spawn(function()
        print("spawn runs first")
    end)
    scope.defer(function()
        print("defer runs after the body waits")
    end)
    print("body")
    scope.wait()
    print(reminder.cancel(), reminder.cancel())

    scope.delay(60, function()
        print("this is never printed either")
    end)
    scope.cancel()
end)
print(status)
```

Output:

```text
spawn runs first
body
defer runs after the body waits
true	false
cancelled
```

### type Channel

What `task.channel` returns, for values of type `T`. Its functions are called with a dot.

The channel has no size limit. A value that every `next` refuses stays in it, so take the values you do not want with a `next` that has no filter.

Close the channel after the last value. When tasks still wait for a channel without a timeout and nothing else is left to run in the scope, `task.scope` raises an error that says so.

Type name in a script: `task.Channel<T>`.

- `read Channel.send(value: T): ()`: hands the value to the task that has waited longest and takes it, or keeps it in the channel, and returns at once. The receiver continues after the current task waits or finishes. Raises when `value` is `nil` and after `close`.
- `read Channel.next(timeout: number?, accept: ((T) -> boolean)?): (T?, ("timeout" | "closed")?)`: returns the oldest value that `accept` returns `true` for, or the oldest value when there is no `accept`. Values that `accept` refuses stay for later calls and for other tasks. When nothing fits, waits up to `timeout` seconds, or without a limit when it is omitted. Then returns `nil` and `"timeout"`, or `nil` and `"closed"` when the channel is closed. A `timeout` of 0 takes a value that is already there and does not wait. `accept` cannot wait or use the same channel. It can be asked about a value more than once, and it can run in another task that uses the channel. When it fails there, it is asked again in the task that waits, and `next` raises the error that comes back. The value stays for others. Raises when `timeout` is negative or not finite. Also raises when it has to wait and the caller is not a task of the scope, or is inside `task.with_timeout`.
- `read Channel.close(): ()`: ends every wait. Values that are already in the channel can still be taken. Calling it again does nothing. A channel needs no `close` for clean-up.

## Short type names

The signatures on this page write these types out in full.

- `task.Status` = `"completed" | "cancelled"`

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `Context`: `ctx.task.now`, `ctx.task.wait_until`, `ctx.task.with_resources`, `ctx.task.with_timeout`, `ctx.task.events`
