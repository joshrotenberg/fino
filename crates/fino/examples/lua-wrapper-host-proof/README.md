# File-backed Lua wrapper host proof

This example stages the [pinned wrapper fixtures](../codex-wrapper-fixture/README.md)
with the [shared library](../../../../lib/lua-wrapper-host/). The support import and the
`luv`, `dkjson` and POSIX stdin shims all use the staged host file. The entry checks
module identity before running the same synthetic peer exercises in the
CLI and the caller-owned Rust VM.

Run from the repository root with Git, Python 3, and clean wrapper checkouts at the
revisions in the linked fixture. Set `CODEX_WRAPPER` and `CLAUDE_WRAPPER` to
their checkout paths.

```sh
cargo build --locked -p fino --bin fino --example embed_codex_wrapper

proof=crates/fino/examples/lua-wrapper-host-proof/verify.py
python3 -B "$proof" --provider codex --wrapper "$CODEX_WRAPPER" \
  --fino target/debug/fino --embed target/debug/examples/embed_codex_wrapper
python3 -B "$proof" --provider claude --wrapper "$CLAUDE_WRAPPER" \
  --fino target/debug/fino --embed target/debug/examples/embed_codex_wrapper
python3 -B "$proof" --provider both --wrapper "$CODEX_WRAPPER" \
  --claude-wrapper "$CLAUDE_WRAPPER" \
  --fino target/debug/fino --embed target/debug/examples/embed_codex_wrapper
```

Each invocation prints `file-backed wrapper host aliases share one instance`,
then the selected fixture summaries. Codex reports 10 reaped synthetic
children and Claude reports seven. The verifier checks the staged Luau files and
compares the complete CLI and embedded output. With `--provider both`, both
wrappers run in one VM for each runner.
