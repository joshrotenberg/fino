# Run things at the same time, wait and set time limits

`@fino/task` runs several jobs at the same time, waits, and stops work that takes too long. Jobs belong to a scope: `task.scope` returns when all of them are done, and it stops what is left when one fails.

The examples start programs with `@fino/process`, which needs macOS or Linux.

Every function, option and limit: [`task`](../reference/task.md) in the module reference.

## Run several commands at once

Save this module as `collect.luau`. It starts one program, reads everything the program prints and returns the result.

<!-- sample: file=collect.luau -->

```luau
--!strict
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")

export type Result = {success: boolean, output: string, errors: string}

local function collect(ctx: host.Context, scope: task.Scope, argv: {string}): Result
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

return collect
```

`scope.spawn(f)` starts `f` as a task. This script starts one task for each command and prints the results in the order of the list.

```luau
--!strict
-- fino: script
local collect = require("./collect")
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

local commands = {
    {"sh", "-c", "sleep 2; echo slow"},
    {"sh", "-c", "sleep 2; echo also slow"},
    {"cat"},
    {"sh", "-c", "echo broken >&2; exit 1"},
}
local results: {[number]: collect.Result} = {}
local started = ctx.task.now()
task.scope(ctx, function(scope)
    for index, argv in commands do
        scope.spawn(function()
            results[index] = collect(ctx, scope, argv)
        end)
    end
end)
for index in commands do
    local result = results[index]
    local text = string.gsub(result.output .. result.errors, "%s+$", "")
    print(index, result.success, text)
end
print("less than 4 seconds:", ctx.task.now() - started < 4)
```

<!-- sample: output -->

```text
1	true	slow
2	true	also slow
3	true	
4	false	broken
less than 4 seconds:	true
```

A program that fails does not stop the others. Check `success`, as with `process.run`. An error that a task does not catch does stop the scope and the other programs, and `task.scope` raises it.

`collect` does two things that a call of `process.spawn` and `child.wait()` alone leaves out. Without them, the script can wait without end.

- It reads both outputs. A program that prints more than a pipe holds, often 64 KiB, stops until someone reads.
- It closes the input. The program does not share the input of the script. It has its own, which stays open until `child.close_stdin()`. A program that reads its input, such as `cat`, waits for the end of it.

`collect` keeps all output in memory and has no `max_output`. Set a time limit [around the scope](#limit-the-time-of-a-whole-job).

When you need the output only after the program has ended, `process.run` is enough. It takes no scope, collects the output itself and keeps to `max_output`. In a task it lets the others run, so these three programs run at the same time.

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
print("less than 3 seconds:", ctx.task.now() - started < 3)
```

<!-- sample: output -->

```text
less than 3 seconds:	true
```

The others do wait when the task calls `process.run` inside `task.with_timeout` or in a coroutine of its own. Use the `timeout` option there.

Tasks take turns on one processor core. Two tasks that only calculate do not finish sooner than one after the other.

## Limit how many run at once

For a long list, start a few workers that take the next item until none is left. This script runs `seq`, which counts up to a number, for each item. Two programs run at a time.

```luau
--!strict
-- fino: script
local collect = require("./collect")
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)

local items = {"10", "20000", "30", "40"}
local sizes: {[string]: number} = {}
local next_index = 1
task.scope(ctx, function(scope)
    for _ = 1, 2 do
        scope.spawn(function()
            while next_index <= #items do
                local item = items[next_index]
                next_index += 1
                local result = collect(ctx, scope, {"seq", item})
                if not result.success then
                    error(`seq {item} failed: {result.errors}`, 0)
                end
                sizes[item] = #result.output
            end
        end)
    end
end)
for _, item in items do
    print(item, sizes[item])
end
```

<!-- sample: output -->

```text
10	21
20000	108894
30	81
40	111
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
print(ok, reason)
```

<!-- sample: output -->

```text
step one	true
false	evaluation deadline exceeded
```

For one command, the `timeout` option of `process.run` is enough. [Run commands](commands.md#set-a-directory-variables-or-a-time-limit)

## More

HTTP requests in different tasks of a scope also run at the same time, with `http.fetch` as well as `http.request`. [HTTP requests and servers](http.md) · [Scoped tasks](../task-scheduler.md) · [Live child handles](../live-child.md)
