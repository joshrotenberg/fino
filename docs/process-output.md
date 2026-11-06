# Inherited child output

Selected contract for the second approved toolbox increment, October 22, 2026.
Implementation/acceptance status is recorded in [progress.md](progress.md).
This extends [bounded process capture](process.md) without changing its defaults.
The full gate passed October 22: 115 Rust tests and 25 PTY/process suites plus
strict Clippy, formatting, all-target build and rustdoc. Actual platform evidence
is macOS; this does not establish other Unix platforms.

`fino.process.run(argv, options?)` accepts independent `stdout` and `stderr`
options: `"capture"` (default) or `"inherit"`. Validate both raw string options,
with all other arguments, before spawning; no coercion or other mode spellings.

```fennel
(local process (require :fino.process))
(local (result failure)
  (process.run ["/bin/echo" "visible now"] {:stdout :inherit :stderr :inherit}))
(assert result (and failure failure.message))
result
```

Inherited output uses the embedding process's OS stdout/stderr descriptors as
they exist at spawn. Fino does not read, capture, decode, prefix, page, merge or
replay those bytes. Child output can appear while `run` is still waiting; the
child must flush its own buffers. Host buffers are not implicitly flushed, so
ordering with buffered host output is not guaranteed. Mixed capture/inherit
modes are supported; each captured stream keeps its own byte order.

Result `stdout`/`stderr` is a byte string (including `""`) for a captured stream,
and absent/nil for an inherited stream. Partial results use the same distinction.
No byte count or delivery guarantee is invented for inherited output. Existing
success/code/signal, stdin counts, result/failure arity and typed interruption
remain unchanged. The default result's fields stay unchanged.

`max-output` limits the combined **captured** bytes only. It is still validated
if both streams inherit, but does not limit bytes written to inherited descriptors.
Captured overflow keeps its existing partial result and owned-child cleanup.
Spawn failures have no partial result. Inherited write errors belong to the child;
its handling determines its exit/signal status. A closed downstream pipe is not
automatically a host `io` failure, quiet success or compiler-style write failure.
No retry or second copy of previously emitted output occurs on failure.

The call remains synchronous on the evaluator. The child stays in a separate
process group, stdin stays EOF or supplied bytes, and the host retains its existing
interrupt/poll/group-kill/direct-child-reap contract. Only captured pipes enter
the nonblocking pump; inherited host descriptors and their flags are not changed.
With no captured pipes, return after direct-child exit; inherited descriptors can
remain open in descendants. The 250 ms drain/pipe-open-after-exit contract applies
only to captured pipes. This remains direct-child ownership, not tree supervision.

In a REPL, inherited bytes may interleave with application background events.
They bypass the line-oriented Output router and pager. Embedders opt in to their
process descriptors explicitly; a Runtime Output sink is not the inherited sink.
No terminal foreground-group transfer, terminal-mode change or interactive stdin
is added. Programs that manipulate a tty, require input or are stopped by terminal
job control (for example TOSTOP) need a later interactive-child design. A blocked
inherited write still leaves the host evaluator free to check interruption and
kill/reap its owned child. No native Lua module/event-loop work is reopened.

Acceptance: real pipe fixtures must observe output before releasing a waiting
child, verify independent/mixed modes and binary bytes, enforce captured-only
limits, distinguish errors/statuses, and prove interruption during blocked
inherited output plus supplied stdin. Check real PTY/REPL help, completion,
inspection, returned identity/arity, recovery and embedding behavior. Run the
full ROADMAP gate before marking the increment complete. Interactive children,
tee/callbacks, arbitrary stream objects, asynchronous jobs and pipelines are out
of scope.

Runtime availability does not promise compiler-time imports. An additional probe
of `(eval-compiler (require :fino.process))` failed at module lookup in both the
new executable and the prior verified release. It did not reach process execution
or inherited writes; the compiler's existing macro require path is unchanged.
Ordinary compiled process consumers still need Fino's host module at runtime.
