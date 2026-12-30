# Run commands

`@fino/process` starts other programs. It works on macOS and Linux.

## Run a command and use its output

Pass the program and its arguments as separate strings. Fino does not use a shell here, so spaces and special characters in an argument need no quoting.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local result = process.run(ctx, {"echo", "two words", "$HOME"})
print(result.stdout)
print(result.success, result.status)
```

<!-- sample: output -->

```text
two words $HOME

true	0
```

`result.stdout` and `result.stderr` hold the captured text, including the last newline. Remove it with `string.gsub`, or split the output into lines. `string.gsub` also returns a count, so put parentheses around the call to keep only the text.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local function trim(text: string): string
    return (string.gsub(text, "^%s*(.-)%s*$", "%1"))
end

local name = trim(assert(process.run(ctx, {"echo", "tea"}).stdout))
print(`<{name}>`)
```

<!-- sample: output -->

```text
<tea>
```

The next script gives the program its input and reads the output line by line.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local result = process.run(ctx, {"sort"}, {input = "pear\napple\nfig\n"})
for line in string.gmatch(assert(result.stdout), "[^\n]+") do
    print("- " .. line)
end
```

<!-- sample: output -->

```text
- apple
- fig
- pear
```

## Check whether it worked

A command that exits with a status other than 0 is a normal result, not an error. Check `success`. A program that cannot start raises an error.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local function run(argv: {string}): string
    local result = process.run(ctx, argv)
    if not result.success then
        error(`{argv[1]} exited with status {result.status}: {result.stderr}`, 0)
    end
    return result.stdout or ""
end

print(run({"printf", "ok"}))
print(pcall(run, {"sh", "-c", "echo broken >&2; exit 3"}))

local started, reason = pcall(run, {"no-such-program"})
print(started, string.split(tostring(reason), "\n")[1])
```

<!-- sample: output -->

```text
ok
false	sh exited with status 3: broken

false	ctx.process.run: spawn: "no-such-program": No such file or directory (os error 2)
```

## Set a directory, variables or a time limit

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

fs.mkdir(ctx, "work", {parents = true})
fs.write(ctx, "work/a.txt", "")
local listing = process.run(ctx, {"ls"}, {cwd = "work"})
print(listing.stdout)

local greeting = process.run(ctx, {"sh", "-c", "echo $GREETING"}, {env = {GREETING = "hello"}})
print(greeting.stdout)

local ok, message = pcall(function()
    return process.run(ctx, {"sleep", "10"}, {timeout_ms = 100})
end)
print(ok, string.split(tostring(message), "\n")[1])
```

<!-- sample: output -->

```text
a.txt

hello

false	ctx.process.run: timeout: exceeded 100 ms deadline
```

`task.with_timeout` limits [several commands together](concurrency.md#limit-the-time-of-a-whole-job).

Set `stdout = "inherit"` or `stderr = "inherit"` to show the output while the program runs instead of capturing it.

## Allow more output

Fino keeps at most 1 MiB of output, counting standard output and standard error together. A command that prints more is stopped and raises an error. Commands such as `git log` and `find` reach this quickly. Raise the limit with `max_output`, in bytes, up to 16 MiB.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local command = {"head", "-c", "2000000", "/dev/zero"}
local ok, reason = pcall(function()
    return process.run(ctx, command)
end)
print(ok, string.split(tostring(reason), "\n")[1])

local result = process.run(ctx, command, {max_output = 4 * 1024 * 1024})
print(#assert(result.stdout))
```

<!-- sample: output -->

```text
false	ctx.process.run: output-limit: combined output exceeded max_output
2000000
```

For more than 16 MiB, let the program write to a file, or read its output in pieces with [`process.spawn`](../live-child.md).

## Use a shell pipeline

`process.shell` runs a line of shell. Pass values as separate arguments and refer to them as `"$1"`, so that the shell never reads them as code.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local result = process.shell(ctx, [[printf '%s\n' "$1" | tr a-z A-Z]], {"it's safe; really"})
print(result.stdout)
```

<!-- sample: output -->

```text
IT'S SAFE; REALLY
```

The status of a shell pipeline is the status of its last command. If an earlier command fails, `success` is still `true`. When that matters, use `process.pipeline`, which starts the programs without a shell and reports each one.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

print("shell", process.shell(ctx, "false | cat").success)

local function run_pipeline(stages: {{string}}): string
    local parts: {string} = {}
    task.scope(ctx, function(scope)
        local pipeline = process.pipeline(ctx, scope, stages)
        pipeline.close_stdin()
        for chunk in pipeline.read_stdout do
            table.insert(parts, chunk)
        end
        for index, exit in pipeline.wait() do
            if not exit.success then
                error(`{stages[index][1]} failed`, 0)
            end
        end
    end)
    return table.concat(parts)
end

print(run_pipeline({{"printf", "b\\na\\n"}, {"sort"}}))
local ok, reason = pcall(run_pipeline, {{"false"}, {"cat"}})
print(ok, string.split(tostring(reason), "\n")[1])
```

<!-- sample: output -->

```text
shell	true
a
b

false	runtime error: false failed
```

[Live child handles](../live-child.md) explains pipelines, how to talk to a program while it runs, and terminals.

The repository has two longer examples: a [Git status report](repository-examples.md#report-git-status) and a [command with a deadline](repository-examples.md#stream-a-command-with-a-deadline).
