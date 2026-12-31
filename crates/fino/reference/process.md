Run other programs, pass them input and read their output.

`process.exit` ends the script with a status of your choice. `process.id` and `process.exit` work everywhere. The other functions need Unix, and `process.spawn_pty` needs macOS or Linux. On Windows they raise an error that says so.

Choose by what you need. `process.run` starts a program, waits for it and returns its output. `process.shell` does the same for a line of shell code. `process.spawn` starts a program that keeps running while the script talks to it. A program that exits with a failure is a normal result: check `result.success`. An error is raised only when the program cannot start, passes a limit or a deadline, or when an argument is invalid. With `on_limit = "return"`, a limit gives a result too.

A program is given as an array of its name and arguments. No shell reads them, so spaces and quotes need no escaping. A name without a slash is looked up in `PATH`. A relative path such as `./tool` starts at the working directory of the program, which `cwd` can change.

## run

Runs a program, waits for it to exit and returns the result. By default it captures standard output and standard error as strings, gives the program empty standard input and sets no time limit.

Raises when the program cannot be started, passes a limit or runs out of time. The text of the error has the form `ctx.process.run: KIND: DETAIL`. The kind says what happened:

- `spawn`: the program could not be started. A program that does not exist gives `spawn: "NAME": No such file or directory`, and a missing `cwd` gives `spawn: cwd "NAME": No such file or directory`. An executable file that the system does not recognize, such as a script without a `#!` line, is run with `/bin/sh`.
- `timeout`: the `timeout` option ran out.
- `output-limit`: the captured output passed `max_output`.
- `pipe-open-after-exit`: a background process that the program started kept the output open for a quarter of a second after the program exited.

The output captured until a `timeout` or an `output-limit` is lost, unless the call has the option `on_limit = "return"`. It then returns a result, with `stopped_by` set, in place of these two errors. A program that Fino cannot stop, such as one of another user, still raises the error.

After any of these errors except `spawn`, and after a result with `stopped_by`, Fino has killed the program and every process in its group, also when the program itself had exited. After any other result, a process that the program left in the background keeps running. To start such a process, send its output elsewhere: `process.shell(ctx, "sleep 60 >/dev/null 2>&1 &")`.

When Fino itself ends during the call, through Ctrl-C, SIGTERM or, on macOS and Linux, SIGKILL, the program and its group are killed too. The `grace` option gives them time before that.

A script tells these apart by searching the text of the error. There is no separate field for the kind.

In a task of a scope, the other tasks go on while the program runs, so several tasks can run programs at the same time. Cancelling the task or its scope stops the program and its group, as a `timeout` does. `handle.cancel()` returns at once, and the scope stays open until the program is gone. Fino looks at the `timeout` when the task gets a turn, so another task that keeps the thread delays it, and a program that has ended by then does not time out. When the task calls `process.run` inside `task.with_timeout` or in a coroutine of its own, the other tasks wait until it returns. Outside a scope, the whole script waits.

```luau platforms=unix reason="Fino starts no programs on Windows"
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local sorted = process.run(ctx, {"sort"}, {input = "pear\napple\n"})
print(sorted.success, sorted.stdout)

local missing = process.run(ctx, {"ls", "no-such-file"})
print(missing.success, missing.status ~= 0, #assert(missing.stderr) > 0)

local ok, message = pcall(function()
    return process.run(ctx, {"sleep", "5"}, {timeout = 0.05})
end)
print(ok, message)
print(string.find(tostring(message), ": timeout: ", 1, true) ~= nil)

local started, reason = pcall(function()
    return process.run(ctx, {"no-such-program"})
end)
print(started, reason)
```

```text
true	apple
pear

false	true	true
false	ctx.process.run: timeout: exceeded 0.05 s deadline
true
false	ctx.process.run: spawn: "no-such-program": No such file or directory (os error 2)
```

## shell

Runs `source` with `/bin/sh -c` and returns the result, with the same options and errors as `process.run`. Use it for pipes, redirection and wildcards.

Pass values as `args` and refer to them as `"$1"`, `"$2"` or `"$@"` in quotes. Do not join them into `source`, where the shell would read them as code. Pass `nil` for `args` when you only need options.

```luau platforms=unix reason="Fino starts no programs on Windows"
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local result = process.shell(ctx, [[printf '%s\n' "$1" | tr a-z A-Z]], {"it's safe; really"})
print(result.stdout)
```

```text
IT'S SAFE; REALLY

```

## spawn

Starts a program and returns at once with a `Child`, so that the script can write to it and read from it while it runs. All three standard streams are pipes.

The child belongs to `scope`, which comes from `task.scope`. When the scope ends, Fino kills the child and every process in its group. On macOS and Linux that also happens when Fino itself is killed. Call `child.wait()` first to let the child finish. After `child.wait()` has returned, Fino kills nothing: a background process that the child left behind keeps running. Read both output streams of a program that writes a lot, because a full pipe stops it.

```luau platforms=unix reason="Fino starts no programs on Windows"
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.scope(ctx, function(scope)
    local child = process.spawn(ctx, scope, {"cat"})
    child.write("hello\n")
    print(child.read_stdout())
    child.close_stdin()
    print(child.wait().success)
end)
```

```text
hello

true
```

## spawn_shell

Starts `source` with `/bin/sh -c` and returns a `Child`, as `process.spawn` does. `args` become `"$1"`, `"$2"` and so on, as in `process.shell`.

```luau platforms=unix reason="Fino starts no programs on Windows"
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.scope(ctx, function(scope)
    local child = process.spawn_shell(ctx, scope, 'echo "got $1"; exit 3', {"one"})
    print(child.read_stdout())
    print(child.wait().status)
end)
```

```text
got one

3
```

## pipeline

Starts several programs and connects the standard output of each to the standard input of the next, without a shell. `stages` is an array with one or more program arrays. `options` applies to every stage. The script writes to the first stage and reads from the last.

If one stage cannot start, the function stops the stages that did and raises. The pipeline belongs to `scope`, as a child from `process.spawn` does. Close the input when you have nothing more to write, or the first program can wait for ever.

```luau platforms=unix reason="Fino starts no programs on Windows"
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.scope(ctx, function(scope)
    local pipeline = process.pipeline(ctx, scope, {{"sort"}, {"uniq", "-d"}})
    pipeline.write("b\na\nb\n")
    pipeline.close_stdin()
    print(pipeline.read_stdout())
    for stage, status in pipeline.wait() do
        print(stage, status.success)
    end
end)
```

```text
b

1	true
2	true
```

## spawn_pty

Starts a program in its own terminal, for programs that behave differently without one or that ask for passwords. Output and errors arrive together through `read`. The terminal usually echoes what you write and ends lines with `\r\n`. The program belongs to `scope`, as a child from `process.spawn` does. A background process that the program leaves behind ends when the program exits or the scope ends, unless it ignores the hangup signal `HUP`.

```luau platforms=linux,macos reason="the function works nowhere else"
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.scope(ctx, function(scope)
    local terminal = process.spawn_pty(ctx, scope, {"stty", "size"}, {rows = 30, columns = 100})
    local output = ""
    for chunk in terminal.read do
        output ..= chunk
    end
    print(string.match(output, "%d+ %d+"), terminal.wait().success)
end)
```

```text
30 100	true
```

## id

Returns the process ID of the program that runs the script. In a program that embeds Fino, that is the program itself. It works on Windows too.

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

fs.write(ctx, "app.pid", tostring(process.id(ctx)))
print(tonumber(fs.read(ctx, "app.pid")) == process.id(ctx))
```

```text
true
```

## parent_id

Returns the process ID of the parent, which is the program that started this one. Returns `nil` when the parent is outside the PID namespace of this process, as in some containers. When the parent exits, the system assigns another one, so the value can change. Raises an error on Windows.

```luau platforms=unix reason="both functions raise an error on Windows"
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local parent = process.parent_id(ctx)
print(parent ~= process.id(ctx))
if parent ~= nil then
    print(process.alive(ctx, parent))
end
```

```text
true
true
```

## alive

Returns whether a process with this ID exists now. It sends no signal, and a process of another user counts too.

`true` can mean less than it seems to:

- The system uses IDs again. Another process can have the ID of one that ended, so store something else with a recorded ID, such as a start time.
- A child that has exited counts as alive until its parent collects its status. For a child from `process.spawn`, `child.wait()` and the end of the scope do that.
- On Linux the ID of a thread counts as well.

Only processes in the PID namespace of the script are visible. A process outside a container gives `false` inside it.

Raises an error when `pid` is not a whole number from 1 to 2147483647, and on Windows for every `pid`.

```luau platforms=unix reason="Fino starts no programs on Windows"
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

task.scope(ctx, function(scope)
    local child = process.spawn(ctx, scope, {"cat"})
    print(process.alive(ctx, child.pid))
    child.close_stdin()
    child.wait()
    print(process.alive(ctx, child.pid))
end)
```

```text
true
false
```

A test can pass a table of its own in place of `ctx`. When the table has only some of the three lookups, `fino check` accepts it only with the type `process.IdentityContext` written out. A call to a missing lookup raises an error.

```luau
--!strict
-- fino: script
local process = require("@fino/process")

local fake: process.IdentityContext = {
    process = {
        alive = function(pid)
            return pid == 42
        end,
    },
}
print(process.alive(fake, 42), process.alive(fake, 43))
print((pcall(process.id, fake)))
```

```text
true	false
false
```

## exit

Ends the script with an exit status, a whole number from 0 to 255. `message` goes to standard error, without a stack trace, and with a line break added unless it ends in one. Nothing runs after the call, also when `status` is 0.

A script that reaches its end exits with 0 and one that raises an error exits with 1, so use `process.exit` for another status, or to report a failure without a stack trace.

Task scopes around the call close first, as they do for an error: their tasks and programs stop and their connections close. Open SQLite transactions roll back.

`pcall` does not stop an exit. The code after that `pcall` does not run either, so do not put clean-up there. Use a `task.scope` for it.

For the type checker, a bare call is not the end of a branch. When the code after it relies on a value that is not `nil`, write `value or process.exit(...)`, or put `error("unreachable")` after the call. `return process.exit(...)` passes the check in a function whose written return type is one value, as in the example. Elsewhere the check can reject it.

Under `fino test`, an exit fails the test that calls it, whatever its status, and the next test runs.

Raises when `status` or `message` is not valid.

```luau status=2
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local function count(text: string?): number
    local number = tonumber(text or "")
    if number == nil then
        return process.exit(ctx, 2, "usage: example.luau COUNT")
    end
    return number
end

print("start")
pcall(function()
    print(string.rep("fino ", count(argv[1])))
end)
print("this line does not run")
```

```text
start
```

```text stderr
usage: example.luau COUNT
```

## type RunOptions

Options for `process.run` and `process.shell`. An unknown key raises an error.

- `cwd`: the working directory of the program. Default: the directory of the script's own process.
- `env`: environment variables to add or change. A value of `false` removes a variable. Everything else is inherited.
- `grace`: how long the program has to clean up, in seconds, a number above 0 and at most 3600. When Fino stops the program, it sends SIGTERM to the program's process group first, and SIGKILL to what is left of the group when the time is up. It goes on as soon as the whole group has ended. The call waits meanwhile, so one with a `timeout` can take that much longer. When a scope is cancelled or fails, the whole script waits. It also applies when Fino itself ends, and Ctrl-C does not cut it short. Default: none, which kills the group at once.
- `input`: the bytes to send to standard input, up to 16 MiB. Default: empty.
- `max_output`: the most bytes to capture from both streams together, from 1 to 16777216. Default 1048576, which is 1 MiB.
- `on_limit`: what happens when the program passes `timeout` or `max_output`. `"raise"` raises an error. `"return"` returns a result with the output captured until then and, with `grace`, what the program wrote while it ended, up to `max_output`. The program and its group are stopped in both cases. Default `"raise"`.
- `timeout`: the time limit in seconds, a number above 0. Fractions are allowed. Default: none.
- `stdout`: `"capture"` returns the output in the result. `"inherit"` sends it straight to the script's own standard output, where it does not count toward `max_output`. Default `"capture"`.
- `stderr`: the same choice for standard error. Default `"capture"`.

## type RunResult

How a program ended and what it wrote.

- `success`: `true` when the exit status is 0 and `stopped_by` is `nil`.
- `status`: the exit status, or 128 plus the signal number when a signal ended the program.
- `signal`: the number of the signal that ended the program, or `nil`.
- `stdout`: the captured standard output, or `nil` when `stdout` was `"inherit"`.
- `stderr`: the captured standard error, or `nil` when `stderr` was `"inherit"`.
- `stdin_bytes`: how many bytes of `input` were written to the program.
- `stdin_complete`: `false` when the program closed its input or exited before all of `input` was written.
- `stopped_by`: with `on_limit = "return"`, the name of the option whose limit the program passed, `"timeout"` or `"max_output"`. `status` then says how the program ended, usually 137 for SIGKILL. The output can end in the middle of a line or of a UTF-8 character. Otherwise `nil`.

## type SpawnOptions

Options for `process.spawn`, `process.spawn_shell` and `process.pipeline`. An unknown key raises an error.

- `cwd`: the working directory of the program. Default: the directory of the script's own process.
- `env`: environment variables to add or change. A value of `false` removes a variable. Everything else is inherited.
- `grace`: how long the program has to clean up when its scope ends or Fino does, in seconds, a number above 0 and at most 3600. Its standard input ends, then SIGTERM comes, and SIGKILL for what is left of its process group when the time is up. The whole script waits until the group has ended, and children stop one after the other, except that all stages of a pipeline are asked at once. Ctrl-C does not cut the wait short. Default: none, which kills the group at once.

## type Child

A running program from `process.spawn` or `process.spawn_shell`. Its functions work only until the scope ends and only in tasks of that scope. While one waits, other tasks in the scope keep running.

- `pid`: the process ID.
- `signal(name)`: sends a signal to the program and its process group. Returns `false` after `wait` has returned the status. A program that has exited can still give `true` before that, so do not use the result to test whether it is running. The names have no `SIG` in front.
- `write`: sends bytes to standard input, and waits while the pipe is full. Raises when the input is closed.
- `close_stdin`: closes standard input, which tells the program that there is no more.
- `read_stdout`: waits for output and returns the next piece, or `nil` when the program has closed the stream. A piece has at most `size` bytes, from 1 to 8192, and is not a whole line. Default 8192.
- `read_stderr`: the same for standard error.
- `wait`: waits for the program to exit and returns its status. A failure status is not an error.

## type Pipeline

Running programs from `process.pipeline`. Stages count from 1. Its functions follow the same rules as those of `Child`.

- `pids`: the process ID of each stage.
- `signal(stage, name)`: sends a signal to one stage and its process group, as `Child.signal` does.
- `write`: sends bytes to standard input of the first stage.
- `close_stdin`: closes standard input of the first stage.
- `read_stdout`: returns the next piece of output from the last stage, or `nil` at the end.
- `read_stderr`: returns the next piece of standard error from one stage, or `nil` at the end.
- `wait`: waits for every stage and returns their statuses in stage order.

## type PtyOptions

Options for `process.spawn_pty`.

- `cwd`: the working directory of the program. Default: the directory of the script's own process.
- `env`: environment variables to add or change. A value of `false` removes a variable. Everything else is inherited.
- `grace`: how long the program has to clean up, as in `SpawnOptions`. A program also gets the hangup signal `HUP` when Fino is killed, because its terminal closes. Default: none.
- `rows`: the height of the terminal, from 1 to 65535. Default 24.
- `columns`: the width of the terminal, from 1 to 65535. Default 80.

## type Pty

A program in its own terminal, from `process.spawn_pty`. Its functions follow the same rules as those of `Child`.

- `pid`: the process ID.
- `signal(name)`: sends a signal to the program and its process group, as `Child.signal` does.
- `write`: types bytes into the terminal. End a line with `\n`. `string.char(3)` is Ctrl-C. Raises when the terminal has closed.
- `read`: waits for output and returns the next piece, or `nil` when every program has closed the terminal. On macOS that is when the program has ended. A piece has at most `size` bytes, from 1 to 8192. Default 8192.
- `resize`: changes the size of the terminal. Both numbers go from 1 to 65535. Raises when the terminal has closed.
- `wait`: waits for the program to exit and returns its status. It does not read: a program that has 64 KiB of unread output can stop until something reads it.

## type ExitStatus

How a program ended.

- `success`: `true` when the exit status is 0.
- `status`: the exit status, or 128 plus the signal number when a signal ended the program.
- `signal`: the number of the signal that ended the program, or `nil`.

## type SignalName

A signal to send. `"TERM"` asks a program to stop, `"KILL"` stops it without a chance to clean up, and `"INT"` is what Ctrl-C sends.
