# Luau agent providers

[agent.luau](../crates/fino/examples/agent-runner/agent.luau) defines the script-facing types for one-shot runs and resident sessions. It is a file beside the [agent runner](../crates/fino/examples/agent-runner/README.md) and does not ship in Fino. Copy it into your project and load it by path, as in `local agent = require("./agent")`. To run agent operations, the caller supplies an `agent.Provider` in its context. `agent.connect(ctx)` returns that capability or raises an error when the host has omitted it. Fino's standard context supplies no agent provider, so a strict script passes its context with a cast: `agent.connect(ctx :: agent.Context)`.

The runner starts one turn and defines its own request and result types.

## Runs and sessions

| Operation | Contract |
| --- | --- |
| `start(request)` | Start a one-shot run. Its `session_id` is absent. |
| `spawn(request)` | Start a resident session and its initial run. The session and run have separate opaque IDs. |
| `list_sessions()` | Snapshot live sessions and their active run IDs, when present. |
| `follow_up(session_id, turn)` | Start a new run on an idle session. Return `busy` while its previous run is unsettled or `unknown_session` after release. |
| `interrupt(run_id)` | Request cancellation for that exact run. A repeated pending request still returns `requested`. A terminal run returns `settled`, and an unrecognized ID returns `unknown_run`. |
| `release(session_id)` | Release an idle session. An active session returns `busy`. Releasing it removes it from discovery and follow-up. |

The request carries an optional provider-local profile name. A follow-up carries the prompt and optional `timeout` in seconds, with fractions. Concrete adapters own profile selection and deadline handling. A provider reports a failure after launch in the terminal event.

## Event journal

Start with cursor `0` and pass the returned cursor to the next `read_events(run_id, cursor)`. A page contains one run's events in ascending sequence order. The cursor is the sequence of the last returned event, or the supplied cursor for an empty page. The first event has sequence 1. Pages are bounded and reads leave earlier events available for replay. Keep the cursor alongside its run ID. An empty page can mean the run is still active. Reading an unknown run or an invalid cursor raises an error.

Events distinguish start, text deltas, tool call phases, and a single finished outcome. The `started` and `completed` events of one tool call share a `call_id`. The finished event settles the run with a succeeded, failed, or cancelled outcome. An interrupt acknowledgement means the request was accepted. The session stays busy until the provider records settlement. A later turn uses a new run ID, so interrupting an old run cannot stop it. The events of a released session stay readable. A provider instance owns its journal lifetime and assigns IDs without reuse.

## Deterministic fixture

<!-- sample: checkout -->

```sh
fino check crates/fino/examples/agent-provider/main.luau
fino crates/fino/examples/agent-provider/main.luau
```

The CLI first checks that its ordinary context is ungranted, then injects a step-driven Luau provider. It reads live text, interrupts a resident run, observes a busy follow-up before settlement, and starts a new run on the same session after cancellation. It also checks journal replay and pagination, an unrelated one-shot run, a stale interrupt, and session release. The Rust host test calls the same scenario in a caller-owned VM. Explicit steps control the mock.

[Provider types](../crates/fino/examples/agent-runner/agent.luau) · [Runnable fixture](../crates/fino/examples/agent-provider/main.luau) · [CLI and embedding tests](../crates/fino/tests/agent_provider.rs) · [Agent epic #15](https://github.com/joshrotenberg/fino/issues/15)

## Provider integrations

The wrapper fixture runs the pinned Codex and Claude Lua libraries against scripted subprocesses. It covers live output, deadlines, cancellation, two turns on the same worker and resource cleanup in both the CLI and a caller-owned Rust VM. The SQLite journal example exercises a live Codex session and recovery from the last committed page. [Wrapper fixture](../crates/fino/examples/codex-wrapper-fixture/README.md) · [Live session and recovery](sqlite.md#resume-a-live-codex-session)
