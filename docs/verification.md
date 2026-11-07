# Provenance and Python acceptance checks

The provenance tools enforce required checks with explicit exceptions under
normal Python, -O, -OO and PYTHONOPTIMIZE. A mismatch raises ValueError, and
the command exits with status 1. Missing files/keys, malformed JSON, UTF-8 decode
errors and native I/O errors retain their Python exceptions.

| Tool | Owned checks |
| --- | --- |
| scripts/toml_compat.py | Immutable Tinytoml engine Git blob, upstream revision/blob references, successful patch application, canonical diff, derived bytes and all three relationship hashes |
| scripts/testbuilder_compat.py | Immutable upstream manifest SHA-256, six original file hashes/Git blobs, original-file symlink rejection, revision/policy/blob references, successful patch application, exact two-line scope, canonical diff, derived bytes and all three relationship hashes |

The TOML six-file upstream manifest is checked by tests/toml_design_probe.py.
The compatibility verifier owns the engine and its derived relationship.
Git applies patches in disposable directories. These development tools support
the existing source and dependency delivery contracts. [TOML contract](toml.md),
[Test.Builder contract](testing.md)

## Check and write ownership

Running either script without arguments compares the stored snapshot and
relationship hashes with reconstructed bytes. A failed check preserves package
files. The imported check() function returns the three verified SHA-256 values.

After a reviewed patch edit, --write regenerates the derived source and the
three hashes. It can repair a stale/missing derived file or stale/missing hash
fields. Immutable-source, revision/policy, patch-application, canonical-diff and
Test.Builder scope checks run before either package write.

Writes retain their existing order. The derived file is written first, followed
by the relationship manifest. A manifest write error propagates and leaves the
earlier derived write in place. Existing manifest fields and insertion order
are retained. Reintroducing a missing hash key can change JSON key order.

tests/provenance_probe.py copies both scripts and complete package trees outside
the checkout. It exercises five interpreter modes, genuine check/write/imported
calls, changed originals, all six Builder original-file symlinks, patch failures
and scope, derived snapshots and relationship fields, regeneration and
path-specific injected derived/manifest write errors. Negative cases check the
expected exception class and message.
The fixture uses explicit exceptions for its own checks. Its child-mode
preflights verify the actual optimization levels.

## Acceptance entry policy

The gate is a documented serial command list. Sixty-five assertion-dependent
entries import terminal_pty.py directly or through another fixture.
development_defaults_context_probe.py is the independent guarded entry.
Both modules check __debug__ before their imports and fixture definitions.
Optimized execution exits with status 1 and this stderr line.

    Acceptance checks require enabled Python assertions. Remove -O/-OO and set PYTHONOPTIMIZE=0.

Normal Python and PYTHONOPTIMIZE=0 retain enabled assertions. The provenance and
acceptance-optimization probes use explicit exceptions and support optimized
execution independently. Their source ASTs are checked for assert statements.
The development verify-rust task runs Cargo check/test/build workflows.

tests/acceptance_optimization_probe.py derives entry names from the current
ROADMAP list, checks top-level from/plain imports and requires a policy for each
entry. Conditional, function-local and dynamic imports require explicit review.
It invokes all 66 guarded scripts directly under -O, -OO and PYTHONOPTIMIZE=1/2.
Every process must produce exactly the guard status/text and zero monitored
fixture-effect events. Four normal controls exercise both entry modules with
unset/zero optimization. A canary proves real writes, directory creation, fork
and subprocess activity reach the recorder.

Build the executable first with cargo build --offline --locked --all-targets.
The normal controls execute existing fixtures with a 90-second per-process
deadline. Guarded processes have a 15-second deadline. Timeout receipts retain
captured child output.

The fixture installs a private sitecustomize audit recorder for those child
processes. It records selected Python filesystem write/preparation and
process-launch events, leaving the operations themselves to execute normally.
Its report write is excluded from the event list and bytecode writes are
disabled. The event set and guarded entry names are recorded with the results.
This coverage applies to the documented gate entries and selected audit events.
Future entries require review of their assertion policy.

Current milestone results and review coverage are recorded in the progress log.
[Progress](progress.md)
