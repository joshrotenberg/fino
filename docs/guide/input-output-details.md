# Environment, input and output in detail

This page has the exact rules of `@fino/env` and `@fino/io`. [Arguments, environment, input and output](arguments.md) shows the everyday use.

Every function, option and limit: [`env`](../reference/env.md) and [`io`](../reference/io.md) in the module reference.

## Environment and output

`@fino/env` looks up a variable through `ctx.env`. An absent variable returns `nil` and a defined empty variable returns `""`. Names must be UTF-8. On Unix, values preserve the original bytes. On Windows, values use Rust’s OS-string encoding, and a console stream requires valid UTF-8.

```luau
local env = require("@fino/env")
local io = require("@fino/io")

return {main = function(ctx)
    io.write_line(ctx, env.get(ctx, "FINO_GREETING") or "hello")
end}
```

`io.write_line` and `io.write_error_line` write to stdout and stderr respectively and append a newline. `io.write` writes exactly the supplied bytes to stdout. The CLI provider flushes the stream and reports failures to the script. Embedders can supply matching tables or opt in to `fino::environment` and `fino::standard_io`. The contracts live in `@fino/env-types` and `@fino/io-types`. [Provider contract](../../crates/fino/stdlib/io-types.luau) · [Embedded checks](../../crates/fino/tests/environment_io.rs)

## Input

`io.read_line` returns the next input line as bytes in a Luau string. It removes LF or CRLF, preserves an empty line as `""`, and returns `nil` at EOF. The last line can end without a newline.

```luau
local io = require("@fino/io")

return {main = function(ctx)
    local line = io.read_line(ctx)
    if line ~= nil then
        io.write_line(ctx, line)
    end
end}
```

For a binary pipe, `io.read(ctx, maxBytes)` returns a nonempty string of at most `maxBytes` or `nil` on EOF. Pass an integer from 1 through 16,384. A short read can return as soon as bytes arrive, while the writer is still open. CR, LF, NUL and invalid UTF-8 are preserved. A terminal's configured line discipline still applies. Byte reads, line reads and piped REPL commands consume the same buffered input. An embedding host that grants binary input supplies `ctx.io.read(maxBytes)` with these semantics. `io.read_all(ctx, max_bytes?)` calls it until EOF and returns everything, or raises when there are more than `max_bytes` bytes, 16 MiB unless set. It passes the limit as a second argument, which a host can ignore. The CLI then returns all the input in one call, with `true` as a second value, so a wrapper that passes on the arguments must also pass on both values. [Binary copy example](../../crates/fino/examples/stdio-bytes.luau) · [Runtime comparison](../runtime-compatibility.md#terminal-input)

`task.with_timeout` limits how long a read waits. When the time runs out part-way through a line, the next read starts with that part.

A piped REPL and its scripts take turns reading the same stream. In a terminal, the script reads from stdin during evaluation, and the editor handles commands when control returns to the prompt. On Unix, Ctrl-C interrupts a waiting read and leaves a live REPL usable. A second Ctrl-C, 100 ms or more after the first, ends an evaluation that caught the first one, once the native call it is in returns or checks for an interruption. On Unix, a script read from a terminal reopens the stdin device for interruptible reads, so the device must be accessible to the runner. An embedded host supplies `ctx.io.read_line` to choose the input source. [Input contract](../../crates/fino/stdlib/io-types.luau) · [CLI and embedding tests](../../crates/fino/tests/input.rs)
