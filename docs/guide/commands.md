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

`result.stdout` and `result.stderr` hold the captured text, including the last newline. Remove it with `string.gsub(text, "%s+$", "")` or split the output into lines.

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

Set `stdout = "inherit"` or `stderr = "inherit"` to show the output while the program runs instead of capturing it.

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

To talk to a program while it runs, connect programs without a shell or use a terminal, see [Live child processes](../live-child.md).

## Example: report Git status

The Git status example uses `@fino/process`, parses Git porcelain, and groups entries by directory. The workspace holds raw paths, and the report percent-escapes bytes such as spaces, newlines, and literal `%` characters so each row occupies one line. [Luau entry](../../crates/fino/examples/git-status/report.luau) · [Git porcelain v2 format](https://git-scm.com/docs/git-status#_porcelain_format_version_2)

On Unix with Git on `PATH`, pass a repository directory to the default entry or the `status` task. With no directory argument, the report uses the current working directory.

<!-- before
git init --quiet .
-->
<!-- sample: checkout -->

```sh
script=crates/fino/examples/git-status/report.luau
fino check "$script"
fino task "$script" status .
fino -i "$script" .
```

`run(ctx, argv, options)` from `@fino/process` delegates to the process provider in `ctx`. Its options include working directory, environment overrides, byte input, stream modes, a capture limit, and a deadline. Captured output is a byte string. An inherited stream has no output field in the result. A nonzero child exit is a result with an exit status. Failures such as inability to start the child raise an error. The standard process provider runs on Unix. [Process module and types](../../crates/fino/stdlib/process.luau)

In the REPL, `workspace.format()` formats the current rows. `workspace.refresh()` reruns Git and updates the same workspace table after the command and parser succeed. A Rust host can load the same entry into its own VM and supply `ctx.process.run` and `ctx.io.write_line`. The integration tests exercise the standard process provider and a replay of its recorded response. [CLI and embedding tests](../../crates/fino/tests/git_status.rs)

If Git is still running when you press **Ctrl-C**, the REPL cancels the command and returns to the prompt. You can format the previous report or call `workspace.refresh()` again. The interrupted refresh test checks that Git has exited, the previous groups and user-added fields survive, and a later refresh picks up a new file. [REPL integration test](../../crates/fino/tests/git_status.rs)

## Example: stream a command with a deadline

Set `stdout` or `stderr` to `"inherit"` to send that stream directly to the host's OS descriptor as the child writes. Each stream defaults to `"capture"`. The Luau task runs a shell command with a deadline, then the dependent task reports completion. [Luau script](../../crates/fino/examples/process-deadline/stream.luau)

<!-- sample: checkout fails=1 -->

```sh
cd crates/fino/examples/process-deadline
fino tasks run stream
FINO_DEMO_TIMEOUT_MS=200 fino tasks run stream
```

In the first run, the child prints its start lines, waits a second, and prints its finish line before the next task. In the second, the child's start lines still arrive live. The deadline stops that task and the command exits with status 1 before the completion task runs.

`timeout_ms` is an optional positive integer in milliseconds. The monotonic clock starts after spawn and includes capture draining. Fino checks for completion when each poll wakes before testing the deadline. On expiry, Fino kills the still-owned process group and reaps the direct child before raising a `ProcessError` with kind `"timeout"`. If the direct child was already reaped, Fino closes any remaining capture pipes. A Rust embedder can read the partial captured bytes with `ProcessError::partial_output()`. The wall time includes spawn and OS cleanup. [Live streaming and cleanup tests](../../crates/fino/tests/unix_process.rs)
