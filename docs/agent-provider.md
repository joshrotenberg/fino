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

`workflow.luau` uses opt-in MCP to discover native sessions and launch a read-only Claude or Codex worker in an existing directory. It prints live text, interrupts the first run, drains that run's journal through settlement, then starts and releases a follow-up on the same worker. The real server smoke uses Due 0.2.1 and an authenticated installation of the selected provider. The default is `claude`.

```sh
fino --mcp check crates/fino/examples/mcp-due/workflow.luau
fino --mcp crates/fino/examples/mcp-due/workflow.luau "$(command -v due)" /path/to/workspace codex
cargo test --locked --features mcp --test mcp_due
python3 crates/fino/examples/mcp-due/verify-resident.py --fino /path/to/fino
```

Due's discovery rows contain native IDs. The resident controls use opaque run and session references issued by the active MCP connection. The adapter projects that session's forward-only item stream into typed start, text, and finished events. It observes the terminal run snapshot before draining the final page, and holds follow-up until the caller has received the terminal event. The demo budgets 20 seconds per worker turn, 12 seconds per MCP call, and 45 seconds overall. An unusually slow Due stop can reach the MCP deadline before Due reports settlement.

The scripted stdio peer checks request order, the read-only and timeout arguments, and release for both providers. It includes text from another run, a nested Claude stream or a Codex reasoning event, and a follow-up journal spread across two pages after its snapshot is terminal. The workflow holds a follow-up locally until it delivers settlement. Another fixture completes the first turn just before the interrupt and checks that the workflow reports the race. The example uses the generic agent event and outcome types in a resident-only adapter.

The Python 3.11+ parity verifier runs on POSIX systems. It starts two live workers per selected provider, one through raw MCP and one through Fino, in separate empty workspaces. Both paths check discovery, live text before cancellation, exact-run interruption, draining pending journal pages after settlement, a new run on the same session, and worker release. The verifier compares the reported discovery count, first-run status, and final `fino-due-follow-up` marker. Its raw path also checks the terminal journal record and native conversation ID, and asks Due directly about the stale run. The Luau path holds premature follow-ups and handles stale interrupts locally. The fixture supplies nonempty discovery data and both providers' text event formats.

The verifier normally shuts down Due over MCP stdin. If shutdown exceeds its deadline, it kills the process group it launched. Tear-down of any worker which started a separate process group still depends on Due and the native provider.

Both routes passed on macOS arm64 with Due 0.2.1. Each discovered zero existing sessions, cancelled the first run, and returned the marker in the follow-up before releasing the worker. The ranges cover two smoke runs per route, including provider startup and calls.

| Provider CLI | Direct MCP | Fino |
| --- | ---: | ---: |
| Claude Code 2.1.339 | 7.95–21.56 s | 5.10–6.69 s |
| Codex CLI 0.173.0 | 7.72–9.61 s | 8.50–10.47 s |

[Workflow](../crates/fino/examples/mcp-due/workflow.luau) · [Due adapter](../crates/fino/examples/mcp-due/resident.luau) · [Stdio fixture](../crates/fino/tests/fixtures/due-resident-stdio.luau) · [Live parity verifier](../crates/fino/examples/mcp-due/verify-resident.py)
