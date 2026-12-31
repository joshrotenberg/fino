# Codex and Claude Lua wrapper fixtures

These fixtures run the unchanged Codex and Claude Lua wrappers through the Fino CLI and a caller-owned Rust VM. Use Python 3, Git, and a Unix host. The verification uses an empty home directory, an explicit Python executable, and no model credentials.

From the Fino checkout, build the runner and run the Codex fixture against a clean [wrapper checkout at `4ccf7ad`](https://github.com/joshrotenberg/codex-wrapper-lua/tree/4ccf7ad938a636dbbfb4fe2e25c0604e6b06ad89).

```sh
cargo build --locked -p fino --bin fino --example embed_codex_wrapper
python3 -B crates/fino/examples/codex-wrapper-fixture/verify.py \
  --fino target/debug/fino \
  --embed target/debug/examples/embed_codex_wrapper \
  --wrapper /path/to/codex-wrapper-lua
```

Run the Claude fixture against a clean [wrapper checkout at `f8bc1df`](https://github.com/joshrotenberg/claude-wrapper-lua/tree/f8bc1df520cf20b0f9c9d67174bd0ba6850a31cd). The same embedded example accepts either staged entry.

```sh
python3 -B crates/fino/examples/codex-wrapper-fixture/verify.py \
  --provider claude \
  --fino target/debug/fino \
  --embed target/debug/examples/embed_codex_wrapper \
  --wrapper /path/to/claude-wrapper-lua
```

Omit `--embed` to run just the analyzer and CLI. The verifier cleans its staged files when it exits.

To run both providers in the same CLI or embedded VM, use the Codex checkout for `--wrapper` and add `--provider both --claude-wrapper /path/to/claude-wrapper-lua`.

## What runs

The verifier copies pinned Git blobs to their original `.lua` paths and declares local package roots and aliases in `fino.modules.toml`. The fixtures import `codex_wrapper` and `claude_wrapper` by name. The checker, CLI and Rust host load the same dependency graph through Fino's ordinary resolver. Each upstream checkout remains untouched. The checker observes the manifest's untyped boundary for the legacy packages, and checks the strict Luau entry and Codex agent adapter.

Both wrappers use the staged [file-backed host](../../../../lib/lua-wrapper-host/) for scoped processes, timers, pipes and JSON. The fixture's spawn callback limits execution to its staged peers. The shared host aliases supply `luv`, `dkjson` and both POSIX stdin module names. [Local dependency maps and the host API](../../../../docs/local-lua-dependencies.md)

### Codex

The upstream peers cover streamed events and stderr, Unicode and JSON null, exact stdin bytes under backpressure, CLI resume, interrupt and deadline cleanup, a resident session with two successful turns, and a stalled resident request. A separate scripted peer controls when the native app-server sends its terminal event. The adapter typed with [agent.luau](../agent-runner/agent.luau) verifies that an interrupt acknowledgement keeps follow-up busy, settles the interrupted run once, and leaves the next turn running when the old ID is interrupted again. Each run reaps ten children.

### Claude

The upstream peers cover native text deltas, Unicode, stderr, JSON null, byte-preserving resume under backpressure, and one-shot cancellation and deadlines. The duplex peer serves two turns on one native session and PID. The interrupt peer holds the first terminal result after acknowledging Claude's native interrupt request. A second send reports busy in that window. After the first result settles, a follow-up succeeds on the same native session and PID. The synthetic interrupted result surfaces as a provider error in Claude's wrapper. This case exercises the wrapper API directly. Each run reaps seven children.

Each requested runner must report completed assertions. The CLI and embedded host reports must match for each provider.

[Agent tooling specification](../../../../docs/agent-tooling-spec.md) · [Agent provider contract](../../../../docs/agent-provider.md)
