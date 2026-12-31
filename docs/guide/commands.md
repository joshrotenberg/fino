# Run commands

`@fino/process` starts other programs. It works on macOS and Linux.

Every function, option and limit: [`process`](../reference/process.md) in the module reference.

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
print(started, reason)
```

<!-- sample: output -->

```text
ok
false	sh exited with status 3: broken

false	ctx.process.run: spawn: "no-such-program": No such file or directory (os error 2)
```

To end your script with the status of the program, pass the status on to `process.exit`.

<!-- sample: file=wrapper.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local result = process.run(ctx, {"sh", "-c", "exit 3"}, {stdout = "inherit", stderr = "inherit"})
if not result.success then
    process.exit(ctx, result.status)
end
```

```sh
fino wrapper.luau || echo "status $?"
```

<!-- sample: output -->

```text
status 3
```

## Pass standard input on

A program does not share the standard input of the script. `process.run` gives it empty input unless you set `input`, and it raises no error for the input that the program did not get. To pass the input on, read it to the end first. This script runs the command in its arguments.

<!-- sample: file=pass-input.luau -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local input = io.read_all(ctx)
print("without input:", process.run(ctx, argv).stdout)
print("with input:", process.run(ctx, argv, {input = input}).stdout)
```

```sh
printf 'tea\n' | fino pass-input.luau cat
```

<!-- sample: output -->

```text
without input:	
with input:	tea

```

`input` can have up to 16 MiB. Captured output stops at 1 MiB unless you [allow more](#allow-more-output). The program starts after the input has ended, so this does not suit a program that asks questions at the terminal. The cookbook script [load-env](../../crates/fino/examples/cookbook/load-env.luau) reads the input only when `--stdin` asks for it.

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
    return process.run(ctx, {"sleep", "10"}, {timeout = 0.1})
end)
print(ok, message)
```

<!-- sample: output -->

```text
a.txt

hello

false	ctx.process.run: timeout: exceeded 0.1 s deadline
```

`timeout` is in seconds, with fractions. `task.with_timeout` limits [several commands together](concurrency.md#limit-the-time-of-a-whole-job).

Set `stdout = "inherit"` or `stderr = "inherit"` to show the output while the program runs instead of capturing it.

## Keep the output of a command that takes too long

With `on_limit = "return"`, a command that passes its `timeout` gives a result instead of an error. `stopped_by` names the limit, and the result has what the command printed until then.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local result = process.shell(ctx, "echo connecting; sleep 10", {}, {timeout = 0.5, on_limit = "return"})
if result.stopped_by == "timeout" then
    print("no answer in time. It printed:", result.stdout)
elseif not result.success then
    print("failed with status", result.status)
end
```

<!-- sample: output -->

```text
no answer in time. It printed:	connecting

```

It does the same for `max_output`, with `stopped_by` set to `"max_output"`. `success` is `false` in both cases.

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
print(ok, reason)

local result = process.run(ctx, command, {max_output = 4 * 1024 * 1024})
print(#assert(result.stdout))
```

<!-- sample: output -->

```text
false	ctx.process.run: output-limit: combined output exceeded max_output
2000000
```

For more than 16 MiB, let the program write to a file, or read its output in pieces with [`process.spawn`](../live-child.md).

## Read the output line by line while the program runs

`process.run` returns when the program has ended. To handle each line as it arrives, start the program with `process.spawn` in a [task scope](concurrency.md). `read_stdout` returns the next piece of output, and a piece can end in the middle of a line. Keep that part for the next piece.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

local function each_line(argv: {string}, handle: (line: string) -> ()): process.ExitStatus
    local status: process.ExitStatus? = nil
    task.scope(ctx, function(scope)
        local child = process.spawn(ctx, scope, argv)
        child.close_stdin()
        scope.spawn(function()
            for chunk in child.read_stderr do
                io.write_error(ctx, chunk)
            end
        end)
        local rest = ""
        for chunk in child.read_stdout do
            local lines = string.split(rest .. chunk, "\n")
            rest = table.remove(lines) or ""
            for _, line in lines do
                handle(line)
            end
        end
        if rest ~= "" then
            handle(rest)
        end
        status = child.wait()
    end)
    return assert(status)
end

local started = ctx.task.now()
local first: number? = nil
local status = each_line({"sh", "-c", "echo building; sleep 2; echo testing; exit 3"}, function(line)
    first = first or ctx.task.now() - started
    print("> " .. line)
end)
print(status.success, status.status)
print("first line before the end:", assert(first) < 2)
```

<!-- sample: output -->

```text
> building
> testing
false	3
first line before the end:	true
```

The second task reads standard error, because a program that writes much there stops until someone reads it. Many programs hold their output back when it does not go to a terminal, so several lines can arrive together. An option of the program, such as `python3 -u`, or a [terminal](../live-child.md#pseudoterminals) avoids that. The cookbook script [prefix-output](../../crates/fino/examples/cookbook/prefix-output.luau) prints the lines of several programs at once.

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

The status of a shell pipeline is the status of its last command. If an earlier command fails, `success` is still `true`. When that matters, run the line with `bash` and `set -o pipefail`. The word after the line is a name for messages, and the values start at `"$1"` as before.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

print("shell", process.shell(ctx, "false | cat").success)

local function pipeline(source: string, args: {string}): process.RunResult
    local argv = {"bash", "-c", "set -o pipefail; " .. source, "pipeline"}
    table.move(args, 1, #args, #argv + 1, argv)
    return process.run(ctx, argv)
end

print(pipeline([[printf '%s\n' "$@" | sort | head -n 1]], {"pear", "fig"}).stdout)
local result = pipeline([[cat "$1" | sort]], {"missing.txt"})
print(result.success, result.stderr)
```

<!-- sample: output -->

```text
shell	true
fig

false	cat: missing.txt: No such file or directory

```

`process.pipeline` starts the programs without a shell and reports each one. This function also collects what each program writes to standard error. Keep that part when you copy it: a program that writes much there stops until someone reads it.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

local function run_pipeline(stages: {{string}}): string
    local output: {string} = {}
    local errors: {string} = {}
    local statuses: {process.ExitStatus} = {}
    task.scope(ctx, function(scope)
        local pipeline = process.pipeline(ctx, scope, stages)
        pipeline.close_stdin()
        for index in stages do
            errors[index] = ""
            scope.spawn(function()
                local chunk = pipeline.read_stderr(index)
                while chunk ~= nil do
                    errors[index] ..= chunk
                    chunk = pipeline.read_stderr(index)
                end
            end)
        end
        for chunk in pipeline.read_stdout do
            table.insert(output, chunk)
        end
        statuses = pipeline.wait()
    end)
    for index, status in statuses do
        if not status.success then
            error(`{stages[index][1]} failed: {errors[index]}`, 0)
        end
    end
    return table.concat(output)
end

print(run_pipeline({{"printf", "b\\na\\n"}, {"sort"}}))
local noisy = {"sh", "-c", "head -c 200000 /dev/zero >&2; echo done"}
print(run_pipeline({noisy, {"cat"}}))
print(pcall(run_pipeline, {{"cat", "missing.txt"}, {"sort"}}))
```

<!-- sample: output -->

```text
a
b

done

false	cat failed: cat: missing.txt: No such file or directory

```

Both forms count a program as failed when a later one stops reading early, as in `yes | head -n 1`.

[Live child handles](../live-child.md) explains pipelines, how to talk to a program while it runs, and terminals.

The repository has two longer examples: a [Git status report](repository-examples.md#report-git-status) and a [command with a deadline](repository-examples.md#stream-a-command-with-a-deadline).
