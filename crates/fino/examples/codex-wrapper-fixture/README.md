# Codex wrapper fixture

This example runs an unchanged Lua wrapper against synthetic Codex peers through the Fino CLI and a caller-owned Rust VM. Use a clean [wrapper checkout at `4ccf7ad`](https://github.com/joshrotenberg/codex-wrapper-lua/tree/4ccf7ad938a636dbbfb4fe2e25c0604e6b06ad89), Python 3, Git, and a Unix host. The verification uses an empty home directory, an explicit Python executable, and no model credentials.

From the Fino checkout:

```sh
cargo build --locked -p fino --bin fino --example embed_codex_wrapper
python3 -B crates/fino/examples/codex-wrapper-fixture/verify.py \
  --fino target/debug/fino \
  --embed target/debug/examples/embed_codex_wrapper \
  --wrapper /path/to/codex-wrapper-lua
```

Omit `--embed` to run just the analyzer and CLI. The verifier cleans its staged files when it exits.

## What runs

The verifier reads the upstream files from pinned Git blobs and stages the Lua source as functions accepting a resolver, keeping the original source bytes intact inside each generated module. A generated Luau module maps bare names to those files. The checker, CLI, and Rust host use that same staged graph. The checker validates the strict entry and agent adapter. The upstream code retains its untyped Lua boundary. The fixture works with Fino's standard features and uses no Lua conversion or dialect markers in the upstream checkout.

The fixture binds the wrapper's `luv`, `dkjson`, and `codex_wrapper.posix_stdin` dependencies to Fino's task scope, child pipes, and JSON. It uses scheduled writable retries and permits only the staged synthetic peers. These bindings cover the tested calls and supply a comparison point for a future reusable adapter.

The upstream peers cover streamed events and stderr, Unicode and JSON null, exact stdin bytes under backpressure, CLI resume, interrupt and deadline cleanup, a resident session with two successful turns, and a stalled resident request. A separate scripted peer controls when the native app-server sends its terminal event. The typed `@fino/agent` fixture verifies that an interrupt acknowledgement keeps follow-up busy, settles the interrupted run once, and leaves the next turn running when the old ID is interrupted again. All ten children in each run are reaped. Each requested runner must report completed assertions. The CLI and embedded host reports must match.

[Agent tooling specification](../../../../docs/agent-tooling-spec.md) · [Agent provider contract](../../../../docs/agent-provider.md)
