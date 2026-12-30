# Run things at the same time, wait and set time limits

`@fino/task` runs several jobs at the same time, waits, and stops work that takes too long. Jobs belong to a scope: `task.scope` returns when all of them are done, and it stops what is left when one fails.

The examples start programs with `@fino/process`, which needs macOS or Linux.

## Run several commands at once

`scope.spawn(f)` starts `f` as a task. Start the program in it with `process.spawn` and wait for it with `child.wait()`.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

local started = ctx.task.now()
task.scope(ctx, function(scope)
    for _, name in {"one", "two", "three"} do
        scope.spawn(function()
            local child = process.spawn(ctx, scope, {"sleep", "1"})
            print(name, child.wait().success)
        end)
    end
end)
print("less than 3 seconds:", ctx.task.now() - started < 3)
```

<!-- sample: output -->

```text
...	true
...	true
...	true
less than 3 seconds:	true
```

The three programs together take about one second. The tasks can finish in any order.

**`process.run` does not run at the same time as other tasks.** It holds the whole script until its program ends. Three calls of `process.run(ctx, {"sleep", "1"})` in `scope.spawn` run one after another.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

local started = ctx.task.now()
task.scope(ctx, function(scope)
    for _ = 1, 3 do
        scope.spawn(function()
            process.run(ctx, {"sleep", "1"})
        end)
    end
end)
print("at least 3 seconds:", ctx.task.now() - started >= 3)
```

<!-- sample: output -->

```text
at least 3 seconds:	true
```

Tasks take turns on one processor core. Two tasks that only calculate do not finish sooner than one after the other.

## Collect the output

A program that prints a lot stops until someone reads its output. Read both streams, then wait. Copy `collect` as it is. This script runs all commands and prints the results in the order of the list.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

type Result = {success: boolean, output: string, errors: string}

local function collect(scope: task.Scope, argv: {string}): Result
    local output: {string}, errors: {string} = {}, {}
    local child = process.spawn(ctx, scope, argv)
    child.close_stdin()
    local errors_done = false
    scope.spawn(function()
        for chunk in child.read_stderr do
            table.insert(errors, chunk)
        end
        errors_done = true
    end)
    for chunk in child.read_stdout do
        table.insert(output, chunk)
    end
    while not errors_done do
        scope.wait(0.01)
    end
    local success = child.wait().success
    return {success = success, output = table.concat(output), errors = table.concat(errors)}
end

local commands = {
    {"sh", "-c", "sleep 0.3; echo slow"},
    {"echo", "quick"},
    {"sh", "-c", "echo broken >&2; exit 1"},
}
local results: {[number]: Result} = {}
task.scope(ctx, function(scope)
    for index, argv in commands do
        scope.spawn(function()
            results[index] = collect(scope, argv)
        end)
    end
end)
for index in commands do
    local result = results[index]
    local text = string.gsub(result.output .. result.errors, "%s+$", "")
    print(index, result.success, text)
end
```

<!-- sample: output -->

```text
1	true	slow
2	true	quick
3	false	broken
```

A program that fails does not stop the others. Check `success`, as with `process.run`. An error that a task does not catch does stop the scope and the other programs, and `task.scope` raises it.

## Limit how many run at once

For a long list, start a few workers that take the next item until none is left.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

local names = {"a", "b", "c", "d", "e"}
local next_index = 1
local done = 0
task.scope(ctx, function(scope)
    for _ = 1, 2 do
        scope.spawn(function()
            while next_index <= #names do
                local name = names[next_index]
                next_index += 1
                local child = process.spawn(ctx, scope, {"test", "-n", name})
                if child.wait().success then
                    done += 1
                end
            end
        end)
    end
end)
print(done)
```

<!-- sample: output -->

```text
5
```

## Wait

`scope.wait(seconds)` pauses one task and lets the others go on. Fractions such as `0.1` work. This script waits until a file appears and gives up after five seconds.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.with_timeout(ctx, 5, function()
    task.scope(ctx, function(scope)
        scope.spawn(function()
            scope.wait(0.2)
            fs.write(ctx, "ready.txt", "")
        end)
        while fs.metadata(ctx, "ready.txt") == nil do
            print("not yet")
            scope.wait(0.15)
        end
    end)
end)
print("ready")
```

<!-- sample: output -->

```text
not yet
...ready
```

## Limit the time of a whole job

`task.with_timeout(ctx, seconds, f)` stops everything in `f` when the time is over: commands, requests and waits. It raises an error, which `pcall` can catch. Put it around the scope, so that the scope stops its programs first.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

local ok, reason = pcall(function()
    task.with_timeout(ctx, 0.5, function()
        print("step one", process.run(ctx, {"true"}).success)
        print("step two", process.run(ctx, {"sleep", "10"}).success)
    end)
end)
print(ok, string.split(tostring(reason), "\n")[1])
```

<!-- sample: output -->

```text
step one	true
false	evaluation deadline exceeded
```

For one command, the `timeout_ms` option of `process.run` is enough. [Run commands](commands.md#set-a-directory-variables-or-a-time-limit)

## More

HTTP requests in different tasks of a scope also run at the same time. [HTTP requests and servers](http.md) · [Scoped tasks](../task-scheduler.md) · [Live child handles](../live-child.md)
