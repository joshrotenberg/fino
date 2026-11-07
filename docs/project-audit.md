# Whole-project audit — November 6, 2026

## Scope and evidence

AR1 assessed baseline `791369e32feae4e94ee147b84e9158710d4c0ab3` through two
read-only Claude Sonnet reviews using kit, followed by local source checks and
temporary-process reproductions. Runs `run-4/session-3` and `run-5/session-4`
completed successfully. A final independent Claude review, run-6/session-5, found no merge blockers
in this report's diff. Minor receipt/reference corrections were applied. Implementation remains unchanged by this increment.

This is a sampled project audit. Trusted executable Fennel/Lua, ordinary task
functions, an embeddable runtime and optional Lua libraries remain the product
model. The review did not assess unverified platforms or select a project license.

Raw receipts and reproduction results are retained under
`target/project-audit-20261106T213203`. These ignored local artifacts include
`claude-core.json`, `claude-adapters.json`, `reproductions.json`,
`additional-reproductions.json` and source hashes. The observations below are
recorded here so the findings survive without those artifacts.

### Coverage

| Surface | Coverage reported by Claude |
| --- | --- |
| All 16 Rust implementation files in src | Fully read in the first pass |
| REPL, module and diagnostics Lua support | Fully read |
| fino.cli, fino.json and fino.toml adapters | Fully read in the second pass |
| Testing caller/tasks, dev tasks/defaults, executable project example | Fully read |
| Report, JSON/TOML consumers, schema preparation/workspace, four embedding examples | Fully read, other examples sampled or unexamined |
| Compatibility reconstruction scripts | Both fully read |
| README, testing/project/loading docs, JSON/TOML/CLI/report/local-running docs | Fully read, embedding/runtime-reference/process docs sampled |
| Testing task Rust/PTY fixtures | Fully read, other representative Rust/PTY/API/delivery tests sampled |
| Vendor code and patch bodies | Selected Test.Builder, Lunajson and Tinytoml paths sampled, no complete upstream conformance review |
| Dependency metadata | Cargo.toml and several vendor manifests read, Cargo.lock unexamined by Claude |

The bulk of the 106 tracked test files was unexamined or sampled. Other example
modules, the whole Fennel compiler and full dependency trees were not exhaustively
read. Reviewers ran no builds or tests. Each encountered a denied Bash request
(a batched read and git check-ignore respectively), reported it and continued
through permitted Read/Grep/Glob tools. Neither reported a direct ROADMAP/progress
read denial in this audit, but only selected portions of those large files were
read. The earlier D2 reviewer had reported direct-read denials. No permissions
were bypassed. Gate counts were checked locally against the prior checkpoint,
not re-established by the reviewers.

## Confirmed findings and bounded responses

### A1 — CLI SIGINT is ineffective during output draining and plain idle input

**Priority high for task-runner reliability.** The executable's signal callback
only calls InterruptHandle.request at [main.rs](../src/main.rs#L594).
The handle deliberately returns false outside an active evaluation at
[interrupt.rs](../src/interrupt.rs#L29). After evaluation, the CLI synchronously
joins the output worker at [main.rs](../src/main.rs#L374) and
[output.rs](../src/output.rs#L123).

A real child queued 100 messages of 60,000 characters, marked its runtime body
complete and blocked draining to a connected unread pipe. SIGINT left the process
alive. Draining the reader then delivered 6,000,100 bytes and allowed status 0.
A separate non-TTY REPL waiting for another line also survived SIGINT, evaluated
another form and exited 0 at EOF. The stdin-source collection control exited from
SIGINT with native subprocess status -2. These observations isolate distinct CLI
phases outside active VM evaluation.

Proposed response is a bounded CLI phase/signal policy and real connected-reader
fixtures. Select termination/status and output-partial-effect behavior explicitly
before coding. Preserve embedding request semantics, interactive input cancellation
and cooperative native-callback limits. The audit does not establish asynchronous
cancellation of arbitrary native file I/O or reproduction on other platforms.

### A2 — Plain REPL result output panics on a closed pipe

**Priority medium.** [terminal.rs](../src/terminal.rs#L581) uses println for
Event::Values. Feeding `1\n2\n3\n` through the plain REPL with stdout's reader
already closed returned 101 and a Rust panic reporting Broken pipe. The connected
reader control returned 0 with the three values. This is separate from the checked
informational-query and data-command paths.

Proposed response is checked terminal-owned output with an explicit closed-reader
contract and focused pipe fixtures. Review other terminal-owned print sites in
the same bounded change. Only the plain result site was reproduced here.

### A3 — TOML error construction can dominate parsing and amplify output

**Priority high for practical data tasks.** Tinytoml's derived
[_error implementation](../vendor/tinytoml/compat/tinytoml.lua#L237) searches for
`.-\n` without a plain search flag, copies the offending line and builds a caret
diagnostic. The public [adapter](../lua/fino/toml.lua#L46) retains that message.

Actual `toml.decode('x=' .. string.rep('a', N))` results were as follows on the
existing debug executable. Times are observations from one run, without benchmark
or cross-host claims.

| Input | Result |
| --- | --- |
| 4,098 bytes, no newline | Returned decode failure with an 8,335-byte message in 0.089 seconds |
| 16,386 bytes, no newline | Returned decode failure with a 32,911-byte message in 1.122 seconds |
| About 1 MiB, no trailing newline | Timed out after 20 seconds and was killed by the fixture |
| 65,539 bytes, trailing newline | Returned decode failure with a 131,215-byte message in 0.042 seconds |

Each completed failure retained the input text in its diagnostic. The unanchored
pattern's retry behavior is a source-based explanation for the no-newline cost.
The 16 MiB input limit does not bound diagnostic size or time. Echoed configuration
values also reach presentation output. No JSON-style input-retention promise was
found in the TOML contract, so that difference alone is an API policy question.

Proposed response is a narrow reproducible derived-engine patch using a plain
newline search and bounded source/caret excerpts, with an explicit diagnostic
policy. Truncating only after adapter return leaves engine work unbounded.
Preserve raw upstream bytes, expected-error identity, real line information and
native interruption. Verify malformed lines both with and without a newline.

### A4 — Copied-binary instructions omit an embedded dependency notice

**Priority medium before distribution.** [local-running.md](local-running.md#L32)
and the [quickstart staging block](quickstart.md#L38) copy Fennel, argparse and
Lunajson notices, omitting Tinytoml's MIT notice. The binary embeds its derived
source at [toml_codec.rs](../src/toml_codec.rs#L10).
[onboarding_pty.py](../tests/onboarding_pty.py#L73) fixes the same incomplete file
set in its expectation. This is a recipe/coverage omission independent of the
unselected project license. No publication occurred.

Proposed response is complete copied-binary notices and an exact onboarding
fixture update, checking the embedded dependency inventory. Ordinary-Lua delivery
has its separate explicit dependency/evidence tree and was not found defective
by this observation.

AR4-A corrects both copied-executable recipes and verifies the declared source
notice inventory and exact bytes. [Source notice inventory](local-running.md)

### A5 — Optimized Python bypasses provenance validation

**Priority medium for verification integrity.** Both
[toml_compat.py](../scripts/toml_compat.py#L25) and
[testbuilder_compat.py](../scripts/testbuilder_compat.py#L15) use assert for required
checks. Temporary copies of each package had an unexpected comment appended to
the derived Lua file. Normal Python rejected each with status 1. `python3 -O`
accepted each with status 0 and printed its verification-success message.

Proposed response is explicit exceptions for development-tool invariants and
fixtures covering optimized Python and PYTHONOPTIMIZE. Review the acceptance
runner's handling of assertion-disabled test scripts separately. Existing gate
receipts were run under the normal interpreter, so this reproduction does not
invalidate their recorded results.

AR4-B1 implements explicit provenance exceptions and optimized-interpreter
regressions. AR4-B2 guards assertion-dependent acceptance entries under the
recorded policy. Milestone acceptance results are in the progress log.
[Verification policy](verification.md)

## Usability, test gaps and API questions

- **Failed task diagnostics.** [test_tools.fnl](../examples/testing/test_tools.fnl#L78)
  raises the aggregate description before emitting captured TAP. Case/assertion
  details remain in workspace.output(), while failed CLI -i never admits that
  workspace. Source and the prior real failure receipt confirm this selected D2
  behavior. Propose checked failure diagnostics while preserving quiet check,
  live successful returns, original unexpected errors and task status 1.
- **Host/locale coverage.** Several codec probes conditionally skip absent ordinary
  Lua or comma locales, while their exit status can remain successful. They print
  host counts and locale outcomes, so the skips are observable. Distinguish missing
  coverage in gate summaries or require those prerequisites in an acceptance mode.
  Historical claims of two hosts/comma-locale execution need their actual receipts.
- **Fixture coupling.** Golden counts and exact source-string replacement fail
  loudly when fixture structure changes. Keep existing assertions and consider
  explicit mutation preconditions or isolated case factories. This is hardening,
  with no demonstrated silent failure in the normal gate.
- **Fennel provenance.** The embedded compiler hash matches the documented
  `c3d45602041e7d8ef8a212563573df040c48a85c648a29fb4597ebed4bc38ec2`.
  Local scoped search found no mechanical comparison for that exact embedded file.
  A hash assertion could make the existing prose pin executable evidence.
- **Rust support contract.** Cargo.toml lacks rust-version. Let-chains in current
  sources require Rust 1.88, and offline locked cargo metadata reports 1.88 for
  mlua/mlua-sys/home. This is a lower bound, with the exact minimum untested here.
  The local compiler was 1.99.1. Select and verify an MSRV before documenting it.
  Rust's stabilization and edition requirement are documented upstream.
  [Rust 1.88 announcement](https://blog.rust-lang.org/2025/06/26/Rust-1.88.0/)
- **Project API distinction.** Project::discover intentionally remains TOML-only,
  while ProjectFile::discover selects either format. Existing embedding/loading
  docs state this compatibility policy. The review's apparent discovery mismatch
  is therefore a documentation clarity option, without a confirmed CLI bug.
- **Documentation drift.** Some testing/loading design sections retain future-tense
  implementation language, and embedding uses a local absolute path example.
  Refresh current guidance while preserving clearly dated historical evidence.
  The immutable Tinytoml baseline manifest's qualification-only status describes
  the raw engine, so changing that pin metadata is unnecessary.
- **Additional sampled gaps.** Non-UTF-8 report filenames lack a dedicated CLI JSON
  fixture despite lower-level encoding coverage. Fennel task-help shows a synthetic
  function label despite richer live function metadata. No repository-owned CI was
  found, with external CI unassessed. These are separate bounded options.

## Proposed order and retained queue

The next scope decision could select the following reliability increments.

1. CLI idle/drain SIGINT policy and checked REPL output, split if required.
2. Bounded TOML diagnostics with plain newline search and cross-host regressions.
3. Copied-binary notices plus provenance-tool verification hardening.

Then finish the already selected TR2 executable Fennel task/artifact delivery,
consider the failure-diagnostics improvement explicitly, and proceed to the TR3
copyable Fennel starter. Feature opportunities should support that starter through
ordinary functions and explicit dependencies. No new graph engine, resolver,
implicit bundling or deferred integration track is selected by this report.

Until human reprioritization, the recorded remaining TR2/TR3 queue stays selected.
The cadence remains active. Proposed audit fixes require selection and must receive
their own verification and Claude review before merging.

## Verification limits

Fresh local work ran the real process reproductions above, temporary altered-pin
normal/optimized comparisons, source/reference/hash checks, offline locked Cargo
metadata and documentation checks. The first long-line reproduction timed out and
was retained, then smaller controlled cases completed. No production code or pins
were modified. Audit docs received a separate read-only Claude diff review. Its access limits
and disposition are recorded in docs/progress.md.

The 57-command gate with 188 Rust tests plus rustdoc, 40 PTY suites and 12 probes
belongs to the inherited D2 checkpoint. This documentation-only assessment does
not rerun that gate or establish upstream codec conformance, full dependency
correctness, MSRV compatibility, platform support or release readiness.


## November 7 selection

After completed TR1–TR3, Josh selected the confirmed audit findings next,
starting with CLI signal/output reliability, and re-enabled the saved cadence.
The current queue is AR2 (A1/A2), AR3 (A3), then AR4 (A4/A5), with read-only
Claude review before each merge. The CLI output contract and bounded first slice
are in [cli-reliability.md](cli-reliability.md). AR2 remains partial until its
idle/drain signal policy and current full acceptance gate pass. The original
observations above remain baseline evidence. Optional usability/features and
release/license/platform proposals await later scope.
