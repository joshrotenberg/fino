# Restartable Seguimi-style reviews in Luau

The example reviews the latest turn of one explicitly selected native session after it ends. It reads the redacted turn from Due's `session_last`, passes excerpts of the prompt and answer to a fresh read-only Due worker, validates the reply shape, and saves a checkpoint before delivering the report to stdout. The child receives the turn as evidence, and its findings are model output. The checkpoint holds the session and turn identifiers, reviewer reference, and findings. It stores no transcript copy.

```sh
fino --mcp check crates/fino/examples/mcp-seguimi/main.luau

fino --mcp crates/fino/examples/mcp-seguimi/main.luau \
  "$(command -v due)" /path/to/workspace FULL_SESSION_ID /path/to/review.json claude

fino crates/fino/examples/mcp-seguimi/recover.luau /path/to/review.json
```

`review` requires Due 0.2.1, the full native session ID, a configured reviewer CLI, and a checkpoint path in an existing directory. The default reviewer is Claude. `recover` validates the saved report and prints the same JSON from a fresh Fino process with no MCP connection. `review` only calls the reviewer for a newer completed turn. A repeat observation returns the saved findings. An open turn, older observation, failed review, or malformed result leaves the previous checkpoint available.

Use one writer per checkpoint in this manual workflow. Fino checks for changes during the review before atomically replacing the file. If the process stops after the replacement but before writing to stdout, `recover` can deliver that report. If it stops before replacement, a retry may run the reviewer again. A checkpoint keeps the most recent successful review.

## Comparison with Seguimi

Seguimi's `claude_reviews_codex_through_restart` integration test is the reference case. A Claude reviewer observes Codex turns, reports items, and sees another completed turn after the original Seguimi server exits and a new server restores its follower. This manual Fino workflow exercises the same observation, review, finding delivery and restart boundaries with an explicit command and a versioned report. Seguimi's resumed follower, retained reviewer conversation, and hook-based delivery remain to be exercised.

The deterministic Fino test uses a stdio peer to supply a Codex turn and require a separate Claude reviewer with read access. It checks replay without another review, rejection of incomplete or rewritten turns, malformed findings, and a reviewer reusing the observed session. It advances the checkpoint on a newer completed turn, accepts one `json`-tagged code block when a reviewer wraps its reply, and leaves another writer's replacement intact if the file changes during a review. Recovery runs in a separate process before and after the advance. A separate closed-pipe smoke verified that the committed finding survived failed stdout delivery.

Seguimi's reference test passed at `4e3171d`. In a live smoke on macOS arm64 with Due 0.2.1 and Claude Code 2.1.339, Due read a synthetic Codex transcript from an isolated home. The transcript claimed a Luau fixture returned `42`, while the file returned `41`. A separate Claude reviewer reported the mismatch, left the fixture unchanged, and saved a report which a second Fino process recovered byte for byte. The final run took 11.37 seconds including recovery.

```sh
cargo test --locked --features mcp --test mcp_due the_luau_seguimi_workflow_recovers_a_review_and_advances_to_a_new_turn
```

[Workflow](../crates/fino/examples/mcp-seguimi/main.luau) · [Due adapter](../crates/fino/examples/mcp-seguimi/review.luau) · [Stdio fixture](../crates/fino/tests/fixtures/seguimi-stdio.luau) · [Seguimi restart fixture](https://github.com/joshrotenberg/seguimi/blob/4e3171d54c2b0d0fe3dca3042f305f758eac3cdb/tests/prototype.rs)
