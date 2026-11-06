# Process toolbox — capture and inherited output

Status: first capture implementation, October 22, 2026. Every Runtime provides
`require("fino.process")`. This adds no CLI flags or task syntax; broader P2 work
remains open. The [local compiler task](build-task.md) is its first real build
consumer, with ordinary functions and inspectable results. Unix behavior is
verified on macOS; other platforms return `unsupported` before spawning.

The October 22 inherited-output increment adds independent `stdout`/`stderr` options:
`"capture"` (default) or `"inherit"`. Inherited streams write directly to the
host OS descriptors while the call waits, and are nil in normal/partial results.
Only captured bytes count against `max-output`. See the [full output contract](process-output.md)
for ownership, buffering, cancellation and embedding limits; current verification
status is recorded in [progress.md](progress.md). This does not add inherited stdin.

## Concrete caller and implementation choice

`examples/schema/prepare.py` already invokes Fino with a literal argv vector to
compile three consumer modules. Local checks use the same pattern. A Fennel
build/check function should be able to invoke a supplied Fino executable, retain
its output/status as ordinary values, and stop its own later steps on failure.
The included `build.compile` now follows that compiler loop with explicit
source/output pairs. Package hashing/copying and the Python preparation entry
remain intact; this is not a preparation-tool replacement.

Lua's [os.execute](https://www.lua.org/manual/5.4/manual.html#pdf-os.execute) and
[io.popen](https://www.lua.org/manual/5.4/manual.html#pdf-io.popen) accept command
strings rather than the argv boundary needed here. A pure-Lua wrapper cannot
manufacture that host primitive. A luv-based implementation would require the
deferred native ABI/loader and loop contract. Select a focused Rust host binding
using `std::process` and the already used `rustix` crate for Unix pipe polling and
group signals; enable only required crate features during implementation. This
is synchronous host I/O, not Lua native-module loading or a general event loop.

## Ordinary module and values

Use an explicit executable, input/output paths and project directory:

```fennel
(local process (require :fino.process))
(local (result failure)
  (process.run [fino-executable "--compile" "-o" output-file input-file]
               {:cwd project-directory
                :env {:FINO_BUILD "fixture" :REMOVE_ME false}
                :max-output 1048576}))
(assert result (and failure failure.message))
(assert result.success result.stderr)
result
```

For a self-contained example with live returned values:

```sh
./target/debug/fino -i -e '(local p (require :fino.process)) (p.run ["/bin/echo" "hello"])'
```

At the prompt, `workspace.stdout` is the captured string, `workspace.code` is 0,
and `script-results.n` is 2 (result followed by nil). Define
`(local process (require :fino.process))` to use Tab completion and
`(h process.run)`; `(i workspace)` shows the ordinary returned table.

`require` returns a table with `run(argv, options?)`. Import itself starts no
process and performs no executable search. Register the built-in module for every
Runtime, without new globals or a CLI-only installation step. The same call works
from scripts, tasks, the REPL and embedding hosts. Ordinary Lua outside Fino needs
a separate implementation; compiling a consumer does not bundle this host module.

Attach signature/help metadata to the actual `run` function. Module member
completion and normal table inspection should work through existing machinery;
no process userdata, special task syntax or inspector protocol is needed.
Introspection does not start commands.

### Arguments and options

Validate and snapshot all inputs before spawning. Read raw table entries without
metamethods; reject unknown options/keys, sparse argv and non-string arguments
rather than silently coercing or ignoring them.

| Input | Selected first-slice meaning |
| --- | --- |
| `argv` | Nonempty dense sequence of strings; first is a nonempty executable. Spaces, quotes, dollar signs and wildcards remain literal. No shell splitting/expansion. |
| `cwd` | Optional nonempty UTF-8 path. Defaults to caller cwd at invocation. Relative paths resolve there, never at the manifest implicitly. Only the child changes cwd. |
| `env` | Optional string-key table; string values replace inherited variables, `false` removes them. Parent environment is unchanged. No implicit environment clearing. |
| `input` | Optional Lua byte string, at most 16 MiB. Default closes child stdin immediately. Supplied bytes are written through a pipe, followed by EOF. No terminal or parent-stdin consumption. |
| `max-output` | Positive integer budget for captured stdout plus stderr combined: default 1 MiB, maximum 16 MiB. Stops runaway capture; not an operating-system resource sandbox. |
| `stdout`, `stderr` | Each is `"capture"` by default, or explicitly `"inherit"`. Only captured streams have result byte strings and count against `max-output`; inherited streams are nil. |

Reject NUL in argv, paths and environment, empty environment keys and keys
containing `=`. Require UTF-8 for these supplied OS-facing strings in the first slice.
Input and captured output are arbitrary Lua byte strings: preserve NUL, invalid
UTF-8 and trailing newlines without decoding or normalizing them.

Resolve an executable containing a path separator against the effective child
cwd before spawn; a bare name uses the child's effective PATH. Pin an absolute
executable in reproducible workflows. Test both relative path and PATH cases:
Rust documents relative executable/current-dir interactions as platform specific
in [Command](https://doc.rust-lang.org/std/process/struct.Command.html).
An explicit shell argv is allowed, e.g. `["/bin/sh" "-c" command]`, but no
shell-string overload or quoting helper is introduced.

### Results and failures

Normal completion returns `result, nil`, including a nonzero child exit or signal:

```lua
{ success = true, code = 0, -- signal absent for a normal exit
  stdout = "...", stderr = "...",
  ["stdin-bytes"] = 0, ["stdin-complete"] = true }
```

`code` and `signal` are mutually exclusive when status is known; signal is the
Unix signal number, without inventing a shell-style exit code. `success` means
exit code zero. See [ExitStatusExt](https://doc.rust-lang.org/std/os/unix/process/trait.ExitStatusExt.html).
The two captured streams retain their own byte order, not a merged chronology.
No automatic printing, pager, logging, retry or assertion occurs.

`stdin-bytes` counts bytes accepted by pipe writes, not proof the program consumed
them. `stdin-complete` means all supplied bytes were accepted; true for default
closed/empty input. Early broken pipe is a normal child behavior: retain status
and set this flag false when bytes remain. Other pipe errors are failures.

Operational failures return `nil, failure`, a plain table with stable `kind`,
human `message`, optional native `os-code` and optional `partial` result.
Initial kinds: `unsupported`, `spawn`, `io`, `output-limit`,
`pipe-open-after-exit`. A pre-spawn failure has no partial result. After spawn,
retain bounded stream prefixes and known status in `partial`; no silent
truncation presented as success. At the combined output limit, stream allocation
depends on read order and is not a promised cross-stream interleaving.
Bad arguments raise before any process effect, distinct from an executable that
was not found. Cleanup errors must remain visible in the failure rather than
being turned into successful completion.

Interruption retains the runtime's existing typed `Interrupted` error, including
CLI status 130 and a usable REPL afterward. Do not convert it to a normal process
failure that a build task might overlook. This first slice does not retain
captured bytes from an interrupted call in a hidden history or print them while
unwinding; prior filesystem/child effects still exist. A later richer error
presentation can expose partial capture without changing interruption identity.

## Ownership, interruption and bounded cleanup

First supported implementation: Unix, verified on macOS. Other platforms return
`unsupported` before spawn; their builds must still compile. Broader supported
platform policy is P5 work, not established by this design probe.

The evaluator owns one synchronous call. Use a nonblocking pipe pump to write
stdin and drain both output streams concurrently, checking InterruptHandle at
least once per pump iteration with polling waits no longer than 10 ms. No Lua
callbacks/reentry, unbounded `wait_with_output`, detached drain workers or
thread joins waiting for descendant EOF. Keep raw bytes outside the line-oriented
`Output` router. Existing background application output remains independent.

Spawn in a new process group using
[CommandExt::process_group](https://doc.rust-lang.org/std/os/unix/process/trait.CommandExt.html#method.process_group).
This separates the child from terminal Ctrl-C: the CLI requests interruption of
its evaluator, and this binding handles its owned subprocess. EOF/supplied-byte stdin
avoids introducing terminal foreground ownership in the first slice.

- While the direct child is owned and unreaped, interruption, I/O failure or
  output overflow closes stdin, kills the owned group with SIGKILL, drains only
  within the byte budget and reaps the direct child. Do not add a graceful-shutdown
  promise without its own timeout/escalation contract.
- Once `try_wait`/`wait` reports exit and reaps the root, never signal its numeric
  PID/PGID again: it can be recycled. Embedders must not externally reap this
  binding's children. Rust's [Child](https://doc.rust-lang.org/std/process/struct.Child.html)
  requires explicit lifecycle management; dropping a handle does not terminate it.
- Root exit and output EOF are distinct. After observing root exit, use a
  250 ms drain budget checked each pump iteration; then close still-open pipes and return
  `pipe-open-after-exit` with partial bytes/status. No blocking reader join.
- Descendants can escape a group or survive after root reaping. This is bounded
  capture and direct-child ownership, not a process-tree supervisor. Do not claim
  all descendants were stopped. If OS cleanup/reaping is still outstanding, the
  call remains in progress; no total hard wall-clock guarantee is made for
  uninterruptible OS operations. Interruption is a request, not proof of exit.

The 1/16 MiB capture budget and 250 ms post-exit drain are selected initial bounds,
not measured performance claims. Keep constants documented/testable. A process
that legitimately runs forever remains running until it exits or is interrupted;
timeouts and process handles require later increments.

## Evidence and remaining work

The standalone `tests/fixtures/process_contract_probe.rs` checks the underlying
host assumptions, independently of Fino. Compile it with warnings denied and run
in a fresh directory (all processes are local fixture executables):

```sh
mkdir -p target/process-probe/caller
rustc --edition 2024 -D warnings tests/fixtures/process_contract_probe.rs -o target/process-probe/probe
FINO_PROCESS_DESIGN_VALUE=parent FINO_PROCESS_DESIGN_REMOVE=parent target/process-probe/probe target/process-probe/caller
```

It checks literal/empty/Unicode argv, child cwd/env isolation, concurrent 256 KiB
binary I/O on each stream, spawn failure versus exit 7, Unix direct-child kill/
reap signal status, and inherited descendant output after root reaping. The
descendant exits itself; no provider, network, shell command or installation.
The probe does **not** verify a production group-kill/polling/cancellation loop,
caps, timeout enforcement or a Lua binding. Its stdlib capture uses unbounded
collection only for fixed-size fixtures, not as the chosen runtime algorithm.

The implementation lives in src/process.rs and is installed by Runtime::new.
`tests/process.rs` exercises argv/context/env/PATH, concurrent binary I/O, default
EOF, early stdin closure, exact/overflow output budgets, validation before
effects, raw table traversal, statuses/spawn failures, descendant-held pipes and
embedding interruption during both quiet blocked input and continuous output.
`tests/process_pty.py` checks actual Tab/help/inspection, live result identity and
arity after `-i`, script/terminal Ctrl-C with direct-child/group cleanup, binary
and piped output, and background host events during a blocking capture.
No escaped-descendant supervision or non-Unix execution is claimed.

Acceptance checklist (full-gate results are recorded in docs/progress.md):

1. Literal argv and UTF-8 path/env validation before effects; cwd/PATH behavior;
   parent cwd/env unchanged; default stdin EOF; exact binary bytes and early closure.
2. Simultaneous input/output larger than pipe buffers; nonzero/signal/spawn
   distinctions; low/default/maximum budgets and bounded partial failure data.
3. Real Ctrl-C and embedding InterruptHandle during blocked input/output; group
   cleanup while root owned; descendant-held pipes after root exit; no reader or
   child leak, stale cancellation or signal against a reaped process identity.
4. REPL completion/help/table inspection without invocation, retained result
   bytes, next evaluation after interruption, existing background/piped output.
5. Full ROADMAP gate, including the separate local compiler consumer suite.

Explicit inherited stdout/stderr extends the first capture slice; its separate
contract and real-pipe/REPL checks are linked above. Interactive children, inherited
stdin, tee/callback streaming, pipelines, asynchronous handles, parallel scheduling,
general timeouts, remote tools and D1–D4 remain outside this increment. The compiler
consumer still captures by default; broader real-tool acceptance remains open.
