# Luau agent providers

`@fino/agent` defines the script-facing types for one-shot runs and resident sessions. The checker can resolve it in ordinary Luau scripts. To run agent operations, the caller supplies an `agent.Provider` in its context. `agent.connect(ctx)` returns that capability or raises an error when the host has omitted it. Fino's standard context supplies no agent provider.

## Runs and sessions

| Operation | Contract |
| --- | --- |
| `start(request)` | Start a one-shot run. Its `session_id` is absent. |
| `spawn(request)` | Start a resident session and its initial run. The session and run have separate opaque IDs. |
| `list_sessions()` | Snapshot live sessions and their active run IDs, when present. |
| `follow_up(session_id, turn)` | Start a new run on an idle session. Return `busy` while its previous run is unsettled or `unknown_session` after release. |
| `interrupt(run_id)` | Request cancellation for that exact run. A repeated pending request still returns `requested`. A terminal run returns `settled`, and an unrecognized ID returns `unknown_run`. |
| `release(session_id)` | Release an idle session. An active session returns `busy`. Releasing it removes it from discovery and follow-up. |

The request carries an optional provider-local profile name. A follow-up carries the prompt and optional timeout in milliseconds. Concrete adapters own profile selection and deadline handling. A provider reports a failure after launch in the terminal event.

## Event journal

Start with cursor `0` and pass the returned cursor to the next `read_events(run_id, cursor)`. A page contains one run's events in ascending sequence order. The cursor is the sequence of the last returned event, or the supplied cursor for an empty page. Pages are bounded and reads leave earlier events available for replay. Keep the cursor alongside its run ID. An empty page can mean the run is still active. Reading an unknown run or an invalid cursor raises an error.

Events distinguish start, text deltas, tool call phases, and a single finished outcome. The finished event settles the run with a succeeded, failed, or cancelled outcome. An interrupt acknowledgement means the request was accepted. The session stays busy until the provider records settlement. A later turn uses a new run ID, so interrupting an old run cannot stop it. A provider instance owns its journal lifetime and assigns IDs without reuse.

## Deterministic fixture

```sh
fino check crates/fino/examples/agent-provider/main.luau
fino crates/fino/examples/agent-provider/main.luau
```

The CLI first checks that its ordinary context is ungranted, then injects a step-driven Luau provider. It reads live text, interrupts a resident run, observes a busy follow-up before settlement, and starts a new run on the same session after cancellation. It also checks journal replay and pagination, an unrelated one-shot run, a stale interrupt, and session release. The Rust host test calls the same scenario in a caller-owned VM. Explicit steps control the mock. Concrete transport participation and deadline qualification belong to the Due integration.

[Provider types](../crates/fino/stdlib/agent.luau) · [Runnable fixture](../crates/fino/examples/agent-provider/main.luau) · [CLI and embedding tests](../crates/fino/tests/agent_provider.rs) · [Agent epic #15](https://github.com/joshrotenberg/fino/issues/15)

## Due resident workflow

`workflow.luau` uses opt-in MCP to discover native sessions and launch a read-only Claude worker in an existing directory. It prints live text, interrupts the first run, drains that run's journal through settlement, then starts and releases a follow-up on the same worker. It uses Due 0.2.1 and a configured Claude installation when run against the real server.

```sh
fino --mcp check crates/fino/examples/mcp-due/workflow.luau
fino --mcp crates/fino/examples/mcp-due/workflow.luau "$(command -v due)" /path/to/workspace
cargo test --locked --features mcp --test mcp_due
```

Due's discovery rows contain native IDs. The resident controls use opaque run and session references issued by the active MCP connection. The adapter projects that session's forward-only item stream into typed start, text, and finished events. It observes the terminal run snapshot before draining the final page, and holds follow-up until the caller has received the terminal event. The demo budgets 20 seconds per worker turn, 12 seconds per MCP call, and 45 seconds overall. An unusually slow Due stop can reach the MCP deadline before Due reports settlement.

The scripted stdio peer checks request order, the read-only and timeout arguments, and release. It includes text from another run and a nested Claude stream alongside the active run's text, and splits the follow-up's journal across two pages after its snapshot is already terminal. The workflow checks that the adapter holds a follow-up locally until it delivers settlement. A second fixture run completes the first turn just before the interrupt and checks that the workflow reports the race. This example uses the generic agent event and outcome types as a resident-only adapter. The replayable provider contract, a second native backend, and CLI parity are separate acceptance steps.

A live smoke against Due 0.2.1 on macOS arm64 used an empty temporary workspace. Claude streamed the start of the tree list, settled as cancelled, and returned `fino-due-follow-up` on the same resident session. The script released the session and exited in 6.57 seconds end to end.

[Workflow](../crates/fino/examples/mcp-due/workflow.luau) · [Due adapter](../crates/fino/examples/mcp-due/resident.luau) · [Stdio fixture](../crates/fino/tests/fixtures/due-resident-stdio.luau)
