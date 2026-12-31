# Live child handles

`@fino/process.spawn(ctx, scope, argv, options?)` launches a child inside a Luau task scope. It takes an argv array and accepts the same `cwd` and `env` options as `@fino/process.run`. The standard Rust host supplies a resource owner to each scope. Live handles currently require Unix.

<!-- sample: wrap=ctx -->

```luau
local process = require("@fino/process")
local task = require("@fino/task")

task.scope(ctx, function(scope)
    local child = process.spawn(ctx, scope, {"/bin/cat"})
    scope.spawn(function()
        child.write("hello\n")
        child.close_stdin()
    end)
    local chunk = child.read_stdout()
    while chunk ~= nil do
        print(chunk)
        chunk = child.read_stdout()
    end
    assert(child.wait().success)
end)
```

- `write(data)` sends a byte string, yielding between partial writes. `close_stdin()` sends EOF. Use one writer task when the child's protocol requires complete writes in order.
- `read_stdout(size?)` and `read_stderr(size?)` return the next chunk of up to 8 KiB, or `nil` at EOF. A pending read yields to other tasks while waiting for bytes. Drain both streams when a child can fill either pipe.
- `wait()` yields until the direct child exits and returns its status, success flag, and signal when applicable. The caller owns stdin closure and output consumption.
- `scope.cancel()` terminates live children in their Unix process groups, closes the child pipes, and reaps the direct children before the scope returns. With the `grace` option it closes a child's stdin, sends SIGTERM and discards the output until the group has ended or the time is up. Scope completion, callback failure, Ctrl-C and SIGTERM also perform cleanup. Use the handle from tasks owned by the spawning scope. A nested scope has separate tasks and children.

The pipe operations use bounded nonblocking reads and writes. When a pipe would block, the task waits until the system reports a change and repeats the operation. [Waiting without polling](task-scheduler.md#waiting-without-polling) The OS pipe capacity provides backpressure. An embedder with its own signal setup should ignore SIGPIPE so a write to closed stdin becomes an I/O error.

On Unix, `wait()` reaps the direct child and ends the scope's ability to signal its process group. Descendants that keep stdout or stderr open can delay EOF even after the direct child exits.

`child.signal(name)` sends a named signal to the child's Unix process group. The names are `HUP`, `INT`, `QUIT`, `KILL`, `TERM`, `USR1`, `USR2`, `STOP`, and `CONT`. It returns `true` when the kernel accepts the signal and `false` once the child has been reaped or the group is gone. The kernel can accept a signal after the child exits. Use `wait()` for the exit status, and use `CONT` to resume a stopped process before expecting a normal exit. The method requires an active scope. Custom providers can support it by supplying a `signal(name)` callback on the live handle.

<!-- before
local process = require("@fino/process")
local child = process.spawn(ctx, scope, {"/bin/sleep", "10"})
-->
<!-- sample: wrap=scope -->

```luau
assert(child.signal("TERM"))
local status = child.wait()
```

[Runnable signal fixture](../crates/fino/examples/process-signals.luau) · [CLI and embedding tests](../crates/fino/tests/process_signals.rs)

<!-- sample: checkout -->

```sh
cargo run --locked -p fino -- crates/fino/examples/live-child.luau
cargo test --locked -p fino --test live_child
```

The fixture reads a readiness banner, replies on stdin, and receives output on both streams. The first scope cancels with the child still live. The embedded test checks for the PID before cancellation and confirms the OS has reaped it before starting the second exchange in the same VM. The second child finishes on stdin EOF and returns exit status 7. [Runnable fixture](../crates/fino/examples/live-child.luau) · [Lifecycle and binary I/O tests](../crates/fino/tests/live_child.rs)

## When Fino is killed

On macOS and Linux, children also stop when Fino is killed with SIGKILL and cannot clean up. This covers `run`, `shell`, `spawn`, `spawn_shell`, `pipeline` and `spawn_pty`. With the first child, Fino starts one guard process, which `ps` lists as `child-guard`. When Fino is gone, the guard kills the process groups of the children that Fino had not reaped, and ends.

A program started with the `grace` option gets SIGTERM first, also from the guard. On macOS a program that is being started at that moment can miss it, and is killed when the period ends. Use it for a program that has to stop programs of its own, such as an agent CLI whose tools run in other process groups. After Fino was killed nobody reads the program's output, so a write to it fails or ends the program with SIGPIPE. In a container whose first process does not reap orphans, the guard stays for the whole period, also when the programs have ended.

Fino does not stop these programs:

- A program that left the child's process group or session, for example with the `setsid` command on Linux.
- A background program whose call completed, or whose `wait()` returned.
- Any child when the guard is killed together with Fino, as an out-of-memory kill of a whole container does, or `killall -KILL fino` on macOS. The guard ignores Ctrl-C and SIGTERM.
- An MCP server started by `@fino/mcp`. It sees the end of its stdin.

In a Rust host the guard is a fork of the host, made with the first child, and it stays until the host ends. It keeps the memory that the host has at that moment, as far as the host changes it later. The host sees one more child process, so it should not wait for all of its children with `waitpid(-1)`. A process that the host forks without exec holds the guard back until it ends too.

## Explicit shell execution

`process.shell(ctx, source, args?, options?)` runs source with the same capture and deadline options as `run`, and like `run` it lets the other tasks go on when a task calls it. `process.spawn_shell(ctx, scope, source, args?, options?)` returns the same live handle as `spawn`, with the scope owning cleanup. Shell execution through the standard host requires Unix. Both helpers invoke `/bin/sh -c` with `$0` set to `fino-sh`. The optional argument array supplies `$1`, `$2`, and the rest of `"$@"`. Pass input values as separate arguments and quote their expansions in the shell source. Pass `nil` for `args` to provide options alone.

<!-- before
local process = require("@fino/process")
-->
<!-- sample: wrap=ctx -->

```luau
local result = process.shell(ctx, [=[printf '%s\n' "$1" | /bin/cat]=], {"hello shell"})
assert(result.success and result.stdout == "hello shell\n")
```

Use `run` and `spawn` for direct argv execution or to choose a different shell explicitly. The shell fixture exchanges live input and output, cancels its first scope on a timer, and starts another shell in the same VM. An embedded test also checks that scope cancellation terminates a background command in the same process group. [Runnable shell fixture](../crates/fino/examples/process-shell.luau) · [CLI and embedding tests](../crates/fino/tests/process_shell.rs)

## Argv pipelines

`process.pipeline(ctx, scope, stages, options?)` starts a nonempty list of argv arrays in a Unix task scope. The optional `cwd`, `env` and `grace` apply to all stages. The host connects each stage's stdout to the next stage's stdin with an OS pipe, so the consumer sets the pace of the producer.

<!-- before
local process = require("@fino/process")
local task = require("@fino/task")
-->
<!-- sample: wrap=ctx -->

```luau
task.scope(ctx, function(scope)
    local pipeline = process.pipeline(ctx, scope, {
        {"/usr/bin/printf", "%s", "hello"},
        {"/usr/bin/tr", "a-z", "A-Z"},
    })
    pipeline.close_stdin()
    local chunk = pipeline.read_stdout()
    while chunk ~= nil do
        print(chunk)
        chunk = pipeline.read_stdout()
    end
    for index, exit in pipeline.wait() do
        assert(exit.success, "stage " .. index .. " failed")
    end
end)
```

- `write(data)` and `close_stdin()` operate on the first stage. `read_stdout(size?)` reads the last stage. `read_stderr(stage, size?)` reads stderr for a one-based stage index. Pipe boundaries and byte-size limits match live child handles.
- Use separate tasks to write stdin and drain output when either can fill a pipe. Drain each stage's stderr when it can produce substantial output. An unread full pipe can stall `wait()`.
- `pids` and the exit statuses from `wait()` follow stage order. A nonzero exit appears in its stage's status. A child that fails to start raises an error and any stages already started are stopped and reaped before it returns.
- `signal(stage, name)` sends a named signal to the process group of one stage, using the same one-based stage index as `read_stderr`.
- Schedule a scope timer to cancel a pipeline on a deadline. The same scope cleanup owns every live stage, including on host interruption. [Runnable pipeline fixture](../crates/fino/examples/process-pipeline.luau) · [CLI and embedding tests](../crates/fino/tests/process_pipeline.rs)

Use `task.with_timeout` around a scope or sequence of process calls to share one operation deadline. [Operation deadlines](task-scheduler.md#operation-deadlines)

## Pseudoterminals

`process.spawn_pty(ctx, scope, argv, options?)` starts a child in its own terminal session through the standard macOS and Linux provider. The child's stdin, stdout, and stderr use the same controlling terminal, and the child can open `/dev/tty`. The host can run with piped standard streams.

<!-- before
local process = require("@fino/process")
-->
<!-- sample: wrap=scope -->

```luau
local terminal = process.spawn_pty(ctx, scope, {"/bin/sh", "-i"}, {rows = 24, columns = 80})
terminal.resize(36, 100)
terminal.write("printf 'hello\\n'\n")
local output = terminal.read(4096)
```

- The `rows` and `columns` options default to 24 and 80. The provider also accepts `cwd` and `env`. The same dimension range applies to `resize(rows, columns)`, from 1 to 65,535.
- `write(data)` sends terminal input and `read(size?)` returns merged terminal output in chunks up to 8 KiB, or `nil` at EOF. Terminal modes determine echo, line buffering, and control characters. With the usual terminal interrupt mode, writing `string.char(3)` sends Ctrl-C to the terminal's foreground process group.
- Output that the script has not read yet can still be read after the program has ended. `wait()` alone does not return while a program waits for room to write: 64 KiB or less can be unread.
- On macOS a program ends only once its output is read or the script waits for it with `wait()`. `read()` reports the end when the program ends, also when the program closed its terminal before. When another process keeps writing after the program has ended, `wait()` keeps 64 KiB of that and closes the terminal.
- `signal(name)` addresses the spawned child's process group and `wait()` reports the direct child's exit status. Reading to EOF can wait for other processes holding the slave open. Scope cleanup terminates the process group while the host still owns the direct child, closes the master, and reaps that child. The kernel delivers terminal hangup according to foreground job control. [Runnable terminal fixture](../crates/fino/examples/process-pty.luau) · [CLI and embedding tests](../crates/fino/tests/process_pty.rs)

## Process ids and liveness

`@fino/process` looks up process ids without starting a child.

<!-- before
local process = require("@fino/process")
local recorded = process.id(ctx)
-->
<!-- sample: wrap=ctx -->

```luau
print(process.id(ctx), process.parent_id(ctx))
if not process.alive(ctx, recorded) then
    print("the recorded process is gone")
end
```

- `id(ctx)` returns the id of the process running the script. In an embedded VM, that is the host.
- `parent_id(ctx)` returns the id of its parent, or `nil` when the parent is outside the caller's PID namespace, as in some containers. After a parent exits, the system assigns another one.
- `alive(ctx, pid)` returns whether a process with this id exists. It sends no signal. A process of another user counts as alive. An exited child counts as alive until its parent reaps it, which `wait()` and scope cleanup do for a live child.
- `alive` raises an error for a pid that is zero, negative, fractional or not a number, and for one above 2147483647 on Unix.
- The system reuses process ids. A `true` result does not prove that the process is the one that had the id earlier. Store another identifying value with a recorded pid, such as a lock or a start time.
- On Windows, `id` works. `parent_id` and `alive` raise an `unsupported` error.

The functions are `id`, `parent_id` and `alive` in `ctx.process`. A custom host can leave out any of them, and the call then raises an error that names the missing lookup. [CLI and embedding tests](../crates/fino/tests/process_ids.rs)
