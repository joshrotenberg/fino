# CLI signal and output reliability — AR2

Josh selected the confirmed audit findings on November 7. AR2 addresses A1/A2
from [the audit](project-audit.md), beginning with checked terminal-owned output.
Signal handling during plain idle input and output draining follows separately.

## Checked terminal output — AR2-A

Terminal result values and document/page output use checked stdout writes and
flushes. A failure, including a closed reader, returns an I/O error to the terminal
owner. The executable reports it through best-effort stderr and exits 1. Earlier
evaluation effects and already-written bytes persist. A fatal terminal output
failure stops admission of later input forms. Successful result text, tabs,
newlines, colors and result numbering retain their existing format.

The same checked writer handles the interactive banner, input-cleared message
and editor notices. Result/page/banner/input-cleared failures return from the
terminal loop. Editor notice failures are recoverable editor errors. They keep
the persisted draft, report through best-effort stderr and return to input. An
empty draft is discarded after its successful notice, following the same editor
ordering. The real pipe/file regressions cover plain-terminal failure paths.
Existing PTY suites exercise healthy interactive/editor/pager compatibility.

Normal completion appends history, reports saved drafts and checks output-worker
closure. Fatal errors use the existing RAII teardown, returning the primary I/O
error. Already saved draft files persist. Pending history append belongs to
normal session completion, as with other early terminal errors. OutputConnection
teardown disconnects and joins; its secondary errors during Drop are best effort.

Terminal-owned diagnostics use best-effort stderr. A disconnected or failed
stderr writer preserves the existing recoverable language/input/editor error
policy and permits the next form. A language diagnostic followed by a successful
form can therefore still exit 0. Fatal stdout errors still exit 1 even when
stderr has also failed. Printing diagnostics cannot produce an I/O panic.

Public terminal embedding receives the original returned I/O error and owns its
exit/presentation policy. The executable's informational queries retain quiet
closed-reader success. Lua data writes, the background output queue/router and
process-output policy retain their documented owners. Queued application output
can fail during connection teardown after later evaluations have already run.
The immediate next-form cutoff here applies to terminal result/document output.

## Idle input and output drain — AR2-B

AR2-B1 selected the policy below. AR2-B2 implements it in the executable's
private Signals state and frontend guards. The standalone probe qualifies the
exit primitive and retained controls. Actual CLI behavior is checked separately
by tests/cli_signals_pty.py.

| Scope when SIGINT is delivered | Selected behavior |
| --- | --- |
| Before CLI callback installation, including stdin source collection and early static queries | Existing OS signal behavior, including Runtime creation and static TOML project configuration before installation. A directly signaled subprocess can report native -SIGINT, with the shell's conventional signal status. |
| An active operation observed by InterruptHandle.request | Existing cooperative request, typed Interrupted delivery, child-process cleanup and host/session recovery. A request reports observation of an active operation, which can finish naturally before another check. |
| Installed callback, command/plain scope, request observes idle | Immediate signal-safe exit 130. This covers non-TTY line input, plain result/document output, command/config/script/task drain, compiler artifact output and final diagnostic/stdio waits. |
| Interactive terminal frontend with both stdin and stdout as TTYs | Protected frontend scope. Rustyline owns raw input cancellation. The callback still requests active operations and leaves idle frontend/presentation handling with the existing owner. Editor/pager children retain their signal delivery, wait/reap and terminal restoration. |

The interactive scope covers the whole terminal call, including setup, editor,
pager and teardown. It also covers that frontend's unsupported-terminal fallback.
Its guard is created separately before each terminal call, including -i after
script/task results. Scope is set before terminal setup, raw mode or any
editor/pager spawn, and restores command scope on success or error before outer
runtime/CLI cleanup. Plain and mixed-TTY streams use the command/plain exit policy.
This matches terminal::run_inner's stdin.is_terminal && stdout.is_terminal
predicate. With redirected stdout under -i, it constructs no Rustyline editor
and uses plain read_line. The executable suite verifies both mixed-TTY directions
and scope-before-setup ordering in real processes. Direct
PID signals during Rustyline input continue through its temporary SIGINT handler.
Keyboard Ctrl-C still clears input and keeps earlier bindings/result numbering.
In protected fallback input or TTY output waits, an idle callback returns after
request=false, so that SIGINT is ignored if the current owner supplies no other
handler. This retained TTY behavior is deliberate in this scope. Command/plain
idle cancellation is the selected new behavior.

Process wrappers can distinguish native signal termination from a numeric exit
130 using wait status or Python's negative subprocess code. The phase difference
is intentional, preserving source collection and typed-cancellation contracts.

### Mechanism and ownership

Use the existing pinned signal-hook 0.3.18 low_level::exit(130), which directly
calls libc::_exit. Its source guarantees signal safety. The callback uses only
InterruptHandle's existing atomics, one private atomic scope flag and that exit
primitive. Its command/plain branch bypasses stdio locks, including a lock held
by the blocked output worker. Rust's process-exit path can flush stdio, so it is
unsuitable inside this signal callback.

Keep the callback registered for the executable's process lifetime. The pinned
signal-hook-registry unregister documentation says removing the final action
leaves an installed handler, which can ignore subsequent signals. The current
run-scoped unregister therefore cannot define the final diagnostic/stdio policy.
A process-lifetime callback keeps its captured handle/scope state alive through
runtime teardown, final reporting and stdio cleanup. A short-lived CLI owns this
registration. Remove the executable Signals Drop unregister action and discard
its registration ID after successful installation. The existing registry owns
the callback and captured Arc state until process exit, with no leaked allocation
helper or new static required. Private Signals retains the scope flag for the
per-call frontend guard. Embedding Runtime/terminal APIs keep their host ownership.

The implementation uses private executable state and a scoped guard around
terminal::run / run_with_results. Main can classify both TTY descriptors before
entering the frontend using its existing stdio ownership. Runtime,
InterruptHandle, OutputConnection and terminal public signatures keep their
existing contracts. The broad protected TTY scope is deliberate, preserving
owned presentation-child cleanup and the existing frontend policy. The selected
hard-exit behavior is command/plain cancellation. TTY output and child waits
retain the frontend's current cancellation behavior.

### Effects and races

Hard exit preserves bytes already delivered to the OS and filesystem effects
already committed. Pending output, buffered bytes, normal history append,
Rust destructors, draft notices and temporary-file cleanup can be skipped.
The connected reader can receive a prefix of an admitted message. An output
connection's usual complete drain applies to normal completion. This explicit
CLI cancellation ends the process with 130 and returns no workspace/ledger.
The signal handler emits no diagnostic, as stdio can be locked or blocked.
For --compile --output FILE, a hard exit before persist can leave a
.fennel-compile-* file in the destination directory. The named destination keeps
its prior contents until the existing atomic persist completes. Such temporary
residue is accepted cancellation output, alongside already-delivered artifact
stdout prefixes. It can be inspected/removed through ordinary filesystem use.

Every signal observing an active operation follows the cooperative request path.
If that operation transitions to a blocked command/plain drain, a subsequent
signal observing idle takes the hard-exit branch. Native callback/blocking I/O
responsiveness follows existing cooperation. Operation IDs keep an old request
from cancelling a different future operation. This policy adds no escalation
while an operation remains active, asynchronous native I/O cancellation, retry
or interrupted-result registry. Native Lua print/io.write and blocking native
callbacks can therefore remain blocked while active even after another SIGINT.
The audited queued-output drain is a post-evaluation case. Runtime Output.emit
uses bounded try_send admission, whose backpressure returns an error. The selected
change addresses inactive drains and plain input; active native I/O keeps its
explicit cooperation requirement.

fino.process.run owns synchronous groups, and its active-operation cleanup/reap
finishes before returning. The process suites assert owned root/descendant cleanup before
idle continuation. Trusted Lua/native code can independently manage detached
children through its existing facilities; those lifetimes remain caller-owned.
A general detached-child registry is outside this selected CLI policy.

### Mechanism and executable evidence

The current local mechanism probe compiles a tiny standalone Rust fixture
against the exact cached signal-hook version named in Cargo.lock, using Cargo
artifact messages to select the current compiler/profile and the repository
toolchain context for rustc. Its offline locked library build supplies artifact
metadata. This command can rebuild stale library artifacts. A previously built
all-targets Fino binary is required for the CLI controls, and checks run serially.
It verifies
exit130 before any reader drains idle/locked-stdout/locked-stderr fixtures.
The stdout/stderr workers retain their stdio locks while writing six million
bytes. The current host emitted 65,536-byte prefixes before exit. This is observed
partial-output evidence, with no promised prefix length.

A separate registration-lifetime control uses the already-locked libc C ABI to
query the actual kernel signal disposition after unregister. It positively
asserts a retained handler distinct from SIG_DFL/SIG_IGN, replacing an earlier
timed-negative inference. This matches signal-hook-registry 1.4.8's warning.
Another mode queues a short stdout string without a newline, then exits130 from
idle with zero delivered bytes, demonstrating buffered-byte discard.

The same probe exercises the actual current CLI's keyboard and direct-SIGINT raw
input handling, active Lua interruption/recovery and same-process-group editor/
pager Ctrl-C. Parent bindings survive and owned children are reaped. These are
preservation controls. The probe's standalone exit handler implements no Runtime
classification or CLI phase bridge.

The actual CLI suite uses a copied executable and connected unread pipes for
command/config/script/task drains, plain input/result/document output, compiler
artifact output and final diagnostics. It waits for process termination before
reading output, checks 130, retained effects and later-form/frontend cutoff, and
keeps healthy full-drain controls. Active cancellation recovers into a new plain
evaluation, then an idle signal exits130. A native process root and descendant
are gone before idle continuation. Sixteen real Runtime completion races allow
natural success or cancellation. Public embedding idle-request behavior and
interactive child cleanup remain covered by the existing Rust and PTY suites.

Both mixed-TTY -i directions take the plain exit path. Both frontend entry points
are protected before startup page output, before Rustyline can install a handler.
The test reads only the first 1024 bytes of the actual million-byte page before
signaling, proving that presentation began while keeping the remainder blocked.
A both-TTY frontend error restores command scope before a blocked final stderr
diagnostic. Source collection retains native -SIGINT. These process cases use
readiness markers/output availability followed by a bounded settling interval
to target inactive waits. They observe external behavior without a private phase
instrumentation API. The active-request recovery and boundary races independently
exercise actual Runtime transitions. The current A1 audit observations remain
baseline failure evidence. Full milestone acceptance requires the fresh gate.

The mixed-TTY cases exercise ,edit and page, assert the plain editor diagnostic,
check that configured editor/pager sentinels never execute, and compare termios
before and after cancellation. Native Lua stdio's unflushed short output is
discarded on idle cancellation and delivered on normal EOF. Race success0 must
have empty stderr. The race sample accepts natural completion, while separate
positive active/idle controls require actual cancellation. Timing-based phase
targeting can fail under severe scheduler delay. Repeated local process runs
and the full gate check reproducibility without adding a private phase hook.
Named compiler atomic-persist/active-cancel behavior has the existing compiler
suite. An idle signal during a regular-file staging write remains source-reviewed,
with its temporary-file residue policy explicit above.


The local focused command is
`FINO_CLI_SIGNAL_POLICY_EVIDENCE=target/cli-signal-policy/probe.json python3 tests/cli_signal_policy_probe.py`,
after creating the evidence parent and building all targets. That optional JSON
contains raw observations. Captured probe-*.log files contain command stdout.
The local check runner's results.json contains command statuses and
source-before.json contains input hashes. These are separate receipt roles.


AR2 acceptance requires both slices and the fresh full ROADMAP gate plus new
applicable fixtures. The current execution evidence is local macOS arm64/Unix.
