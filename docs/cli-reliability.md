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

Before implementation, select a CLI phase policy for actual SIGINT during plain
idle stdin and connected unread output draining. Define exit status, admitted and
partial output, later-form effects and interactive input handling explicitly.
Preserve InterruptHandle's idle request semantics, typed active-VM interruption,
child cleanup/reaping and cooperative native callbacks. The new policy must be
verified in actual processes with connected readers as well as the existing
interactive/source/script/task/config/compiler boundary suites.

AR2 acceptance requires both slices and the fresh full ROADMAP gate plus new
applicable fixtures. The current execution evidence is local macOS arm64/Unix.
