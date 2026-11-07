# Provenance and Python acceptance checks

The provenance tools enforce required checks with explicit exceptions under
normal Python, -O, -OO and PYTHONOPTIMIZE. A mismatch raises ValueError, and
the command exits with status 1. Missing files/keys, malformed JSON, UTF-8 decode
errors and native I/O errors retain their Python exceptions.

| Tool | Owned checks |
| --- | --- |
| scripts/toml_compat.py | Immutable Tinytoml engine Git blob, compatibility revision/blob references, successful patch application, canonical diff, derived bytes and all three relationship hashes |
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

Before adding provenance_probe.py, the November 7 inventory found 66 Python
commands in the ROADMAP gate, with assertions used throughout. Sixty-five
entries import terminal_pty.py directly
or through another fixture. development_defaults_context_probe.py is the sole
independent entry. The gate is a documented serial command list. The development
verify-rust task runs Cargo check/test/build workflows.

Those 66 existing entries currently depend on an assertion-enabled interpreter.
The selected follow-up will reject optimized execution in terminal_pty.py
before fixture work and in the independent context probe. It will verify every
listed entry under optimized execution and add focused normal-entry controls.
The explicit-check provenance probe supports optimized execution independently.
Future gate entries will require review of their assertion policy.

AR4 remains partial until those entry guards and the fresh complete milestone
gate pass. Current check results and review coverage are recorded in the
progress log. [Progress](progress.md)
