# Explicit directory preparation

Contract selected October 22, 2026 for the third approved toolbox increment.
Verification status and exact evidence live in [progress.md](progress.md).
This is one directory-creation primitive, not a general filesystem framework.
Implemented and verified October 22: 118 Rust tests and all 26 PTY/process suites,
strict Clippy, formatting, all-target build, rustdoc and rebuilt release onboarding.

Every Runtime provides `require("fino.fs")` with `mkdir(path, options?)`.
Import and help/completion do not touch the filesystem. `path` must be a nonempty
UTF-8 string without NUL. Options is absent/nil or a table with only `parents`,
a boolean defaulting to false. Validate the whole request using raw entries
before any filesystem effects; invalid arguments raise. No coercion, metamethod
calls, shell/tilde/glob expansion or new global variables.

```fennel
(local fs (require :fino.fs))
(local (ok failure) (fs.mkdir "target/report-build/report" {:parents true}))
(assert ok (and failure failure.message))
```

With `parents=false`, create exactly one directory; a missing parent, existing
directory/file or existing final symlink is an error. With `parents=true`, create
missing ancestors and succeed when the target already resolves to a directory,
including a symlink to one. An existing file, dangling symlink or symlink to a
file cannot become a directory. Intermediate symlinks follow normal OS path
resolution in either mode. No canonicalization or path containment is promised;
this is trusted filesystem access, not a sandbox or race-proof symlink policy.

Use Rust's ordinary create_dir/create_dir_all behavior. Relative paths resolve
against process cwd at the call, independently of script/project module roots;
cwd is never changed. `.` and `..` retain OS path meaning. New Unix directories
use 0777 masked by the process umask; existing directory modes are unchanged.
There is no permission override, chmod, rollback, traversal, copy, deletion or
receipt/hash/JSON facility. Non-Unix permissions use the platform's native rules;
actual evidence is macOS only.

Success returns exactly `true, nil`, including an existing directory accepted
by parents=true. It does not claim exclusive ownership or report a racy created
count. Operational failure returns exactly `nil, failure`, a plain table with
`operation="mkdir"`, the original `path`, `kind`, `message` and optional native
`os-code`. Stable kinds are `already-exists`, `not-found`, `permission-denied`,
`not-directory` and fallback `io`. Native messages/codes can vary by platform and
which component failed; they are not fabricated as source spans. Earlier created
ancestors/effects remain after failure. No retries or atomic batch guarantee.

Interruption is checked before/after the synchronous OS call and retains the
typed runtime Interrupted error, rather than becoming a failure table. The call
cannot be preempted while blocked inside the filesystem. A cancellation received
during creation can leave directories created even when no success is returned.

## A real preparation caller

The ordinary `prepare.directories(...)` function in
[prepare.fnl](../examples/project/src/prepare.fnl) validates an entire nonempty
list of directory paths, then calls mkdir with parents=true in order. It returns
a workspace with success, total, completed, steps, a documented describe closure
and a failed reference on first operational failure. Each step retains path,
result or failure. It prints nothing; prior directories remain and later ones
are skipped. The `prepare` task invokes its thin run wrapper, printing a summary
on success or raising on failure. Static listing/help never import this module.

Before the existing [compiler task](build-task.md), explicitly prepare parents:

```sh
./target/debug/fino --project examples/project --task prepare target/report-build/report
./target/debug/fino --project examples/project --task compile ./target/debug/fino examples/report/summary.fnl target/report-build/report/summary.lua examples/summarize.fnl target/report-build/summarize.lua
```

Both functions use caller-relative paths and can be composed with ordinary calls.
The compiler and compiler task do not create parents implicitly. This does not
replace schema/prepare.py, its pinned export verification, copying or receipts.
Use `-i` to inspect a successful preparation workspace and require/call the helper
directly to inspect an operational failure without the task wrapper's rethrow.

Acceptance: actual directories/errors, all argument validation before effects,
existing files/directories, symlinks, native Unix modes/umask, repeatability,
caller cwd, earlier effects after failure and live metadata/identity. Exercise
scripts, a Rust embedding host, static task queries, actual preparation followed
by compilation, relocated emitted preparation Lua and real PTY inspection; run
the full ROADMAP gate before marking the increment complete.
