# Agent tooling specification

This working specification covers [the agent tooling umbrella epic](https://github.com/joshrotenberg/fino/issues/20). It describes the contracts to exercise in the next slices. [Issue #15](https://github.com/joshrotenberg/fino/issues/15) tracks delivery of the session and independent review workflows.

## Ownership

| Owner | Responsibility |
| --- | --- |
| Fino | Run and check Luau in the CLI and embedded Rust. Own host capabilities, task and child lifetimes, MCP transports and schemas, and execution and packaging for reusable tools. |
| Provider libraries | Speak native provider protocols, normalize provider events at the typed boundary, and preserve provider-specific controls and diagnostics. The existing Codex and Claude Lua wrappers are dependencies for the first integration. |
| Applications | Choose profiles and permissions, orchestrate runs and reviews, persist workflow state, and decide when a tool can be shared or granted more authority. Seguimi and Varo are reference applications. |
| Taro and Radice | Taro may supply generated Luau through the ordinary runtime. Radice is a candidate for serving promoted tools. Each can evolve independently of Fino. |

## Agent runs and sessions

The existing [agent contract](agent-provider.md) is the common Luau surface. Its types are in [agent.luau](../crates/fino/examples/agent-runner/agent.luau), which scripts load by path, and the host grants an `agent.Provider` to scripts that need it. Loading declarations never starts a provider. Ordinary scripts receive no default agent provider. Use matching declarations for the CLI and embedded host.

- One-shot runs have a run ID. A resident session has its own ID and a new run ID per turn. Keep native conversation IDs opaque and scoped to the provider. Represent in-process and durable resume separately when a provider supports both.
- Journal events belong to one run and use an ordered cursor. Polling an empty page means no events are currently available. Exactly one terminal event settles each run. Keep text, tool events, and the terminal outcome distinguishable.
- Interrupt the exact run. Provider acknowledgement and run settlement are separate observations. A session remains busy until settlement. An old run ID cannot cancel a later turn. The host owns cleanup of its local resources. It should report a cleanup failure if it cannot confirm release.
- Preserve provider diagnostics at the adapter boundary. Expose provider-specific operations only where the adapter supports them. Keep provider credentials in the host. Reviewing and resuming a workflow use the grants chosen by that host.

### First implementation slice

Make the Codex wrapper spike reproducible before selecting a public compatibility API. It ran an unchanged wrapper checkout against synthetic CLI peers inside Fino. The original in-memory loader and host bindings were trial code. Use [Codex wrapper revision `4ccf7ad`](https://github.com/joshrotenberg/codex-wrapper-lua/tree/4ccf7ad938a636dbbfb4fe2e25c0604e6b06ad89) as the initial reference.

1. Start from a clean, pinned wrapper checkout and use its upstream synthetic peers. Keep wrapper source unchanged. Use one explicit dependency mapping for bare imports such as `codex_wrapper.client`, `luv`, and `dkjson`. Verify that `fino check`, the CLI runner, and a caller-owned Rust VM use the same mappings and declarations. An embedded fixture can prove the bindings first. Record any conversion separately. [The Lua conversion draft](https://github.com/joshrotenberg/fino/pull/21) is optional for the first fixture, which must work without adding dialect markers to the upstream source.
2. Bind the exercised subset of the wrapper's process, timer, and JSON dependencies. Reuse Fino's [scoped child handles](live-child.md), [scheduler](task-scheduler.md), and [JSON values](guide/json.md). Cover incremental stdin and output, backpressure, EOF, timer cancellation, JSON null and empty container shape, and rejection of trailing frame data. Keep these bindings scoped to the fixture until there is evidence for a reusable library.
3. Check the consumer through Fino's normal analyzer. In automated runs with no provider credentials, verify one-shot streaming before completion, cancellation and deadlines, two turns on one resident child, and reaping on release and errors. Exercise a follow-up after cancellation or a deadline and run a new one-shot in the same VM. Record which paths use the wrapper's own API and which project its events onto the agent contract.
4. Exercise the resident interrupt race in the agent adapter. Have the synthetic peer acknowledge interruption and hold back the terminal event. Assert that follow-up returns `busy` while the run is unsettled and that the first run emits exactly one terminal event. Then start a new turn while retaining the first run ID. An interrupt for that old ID leaves the second turn running, and the second turn completes normally.
5. Qualify the whole fixture through the CLI and a caller-owned Rust VM before calling the integration supported. Compare the standalone wrapper on the same synthetic inputs where its fixture supports it. Add Claude and authenticated smoke runs after the synthetic path is repeatable.

The adapter can begin as a library or an example. Decide where to ship it after the fixture shows which behaviors the two wrappers share. Check changes to the common session contract with the [typed provider fixture](agent-provider.md#deterministic-fixture) and the [Codex and Claude wrapper fixture](../crates/fino/examples/codex-wrapper-fixture/README.md).

## Code mode and reusable tools

Start with a trusted, read-only fixture. Discover a short list with `search`, retrieve selected signatures and schemas with `describe`, and execute a Luau composition through a scoped `run`. Ordinary MCP calls remain available. Use `file_summary` over multiple declared inputs and compare the result with direct MCP calls. Track latency and model context separately from correctness. Start discovery with the [existing keyword baseline](mcp-consumers.md#search-by-description).

- Each run gets a fresh execution context with an explicit set of host functions. Authorize each tool call against the run's grant. Apply deadlines and limits to execution and nested calls. Keep the structured result separate from bounded logs and diagnostic events.
- Include an omitted input and a denied capability. Assert that the handler for a denied call is never invoked. Exercise deadlines separately with a CPU-bound Luau loop and a stalled nested tool call. In each case verify that the run settles, the resources it owns are released, and a subsequent run succeeds in the same host. Replays use fixtures or recorded replies with sensitive data removed. Real side effects stay out of replay.
- Qualify agent-generated or untrusted code against a suitable isolation backend before admitting it. The [execution provider contract](execution-providers.md) already distinguishes trusted local execution and offline artifact replay. Those fixtures give us a starting point for evaluating code-mode isolation.

Varo can prototype a registry on top of the existing `.finomcp` artifact metadata. Store draft source with schemas, declared capabilities, and fixtures. Promotion requires expected outputs on held-out inputs and authority checks. Review promotion when sharing a tool or increasing its authority. Search exposes the reviewed version and its required capabilities. Measure discovery misses before adding richer ranking. Evaluate Radice as a serving path once promotion works end to end.

## Plugin and reference workflows

The Fino plugin starts as skills with runnable examples for writing, checking, testing, and running a script, then authoring or calling a typed MCP tool. Verify those examples using only the documented Fino install and explicit provider setup. Use the script and tool interfaces from ordinary Fino so the examples also run outside the plugin.

Use day-to-day session management and independent reviews to prioritize gaps in Git and GitHub, terminal and workspace access, model APIs, and durable journals and artifacts. Track each integration in its owning repository. Link the evidence from #20 and keep the requirements in this specification aligned as those workflows gain coverage.

## Develop Fino with Fino

Use the Fino agent toolkit for day-to-day development of this repository. Exercise worker orchestration, live events, exact-run cancellation, and recovery from persisted state. Use Fino to take real changes through isolated workspaces, checks, independent read-only review, and merge.

The [one-shot implementation example](../crates/fino/examples/codex-implementation/README.md) shows how to dispatch a single worker in a clean linked worktree and verify the retained turn and its permissions.

Run the queue on Unix with Fino and an authenticated `gh` on PATH. It lists open PRs for `joshrotenberg/fino` in number order. Each tab-separated row gives the PR number, GitHub state (`draft` or `open`), current head SHA, JSON-quoted title, current action, next owner, decision SHA and decision comment URL. A dash marks an unavailable value. A malformed marker still has an evidence URL. The inventory uses REST. A read-only GraphQL query follows GitHub’s comment cursors so deletions on earlier pages cannot shift an unread handoff past the cursor. After collecting comments, the queue rechecks PRs with recorded clearances for edited, withdrawn or superseding decisions. It then rereads the open PRs and selects the decision for each refreshed head. A PR opened during that scan shows `refresh queue` until its comments are read. For an open or draft clearance, one final GitHub response confirms the selected comment, current PR state and the last comment cursor. An edit or addition anywhere in the conversation during the clearance recheck prompts a refresh, as does withdrawal of the selected decision. The queue uses GitHub’s clock and treats an update in the same second as the start of the recheck as concurrent. Each row describes the records observed for that PR during the scan. Before merging, confirm the PR still has the clearance and require its live head to match, for example with `gh pr merge "$pr_number" --match-head-commit "$cleared_sha"`. [Queue tool](https://github.com/joshrotenberg/fino/issues/27) · [Review handoffs](https://github.com/joshrotenberg/fino/issues/113)

```sh
fino scripts/pr-review-queue.luau
fino test scripts/pr-review-queue.test.luau
```

The raw API fixture runs the queue’s GitHub filter with the `jq` CLI. The live queue uses the evaluator built into `gh`.

The coordinator puts the handoff in the same PR conversation comment as the finding, clearance or discussion request. Start the comment with a plain-text line in this format, substituting the full reviewed head SHA and the person or role who should act next. Put the reason or evidence below it.

```text
Fino queue: hold 0941386a003b624fa08727c5176511d00542359e | PR owner

Preserve batch continuation when the downstream reader closes. Return the updated head for review.
```

Use `hold` to request a fix, `clear` to hand the reviewed head to the merger, or `discuss` to request a decision. The queue reads marked comments from repository owners, members and collaborators. The most recently created matching comment for the current head sets the action. A first line that starts with `Fino queue` (ignoring case and leading whitespace) is reserved for a decision if it contains the owner separator `|` or has a colon after the prefix and any following whitespace. Keep the marker line within 512 characters and put longer explanations below it. A malformed or oversized decision shows `correct handoff` with a link to fix it and cancels any earlier clearance for that PR. Correct the marker or record a valid decision for the current head. If only an older head has a decision, the row links that decision and calls for fresh review. An unmarked open PR needs review. An unmarked draft awaits its owner’s handoff, and a draft with clearance still needs its owner to mark it ready. [Example hold on #109](https://github.com/joshrotenberg/fino/pull/109#issuecomment-7680371594)

### Run an independent review

Use a clean detached checkout at the full head SHA from the queue or PR metadata. Run the reviewer from a separate checkout containing the runner. Pass the worktree root, PR number, and full diff base and head SHAs. The runner checks the root, detached HEAD, and cleanliness both before and after review. It starts an ephemeral Codex CLI session in a fresh directory under `/tmp`, with a read-only policy and approval prompts disabled. The reviewer receives the subject path as input and starts outside the subject's project instructions. On Codex CLI 0.176.0 the runner passes `-c 'approval_policy="never"'` to `codex exec` for both ordinary and journaled reviews. The CLI must also support `--output-schema`, `--output-last-message`, and `--ignore-user-config`.

Use a complete Codex CLI installation for fresh reviews. If you stage the tools on a restricted PATH, keep Codex’s installed directory layout so it can find its bundled helpers. Codex CLI 0.176.0 can invoke `codex-code-mode-host` beside the actual executable. The [staged recovery rehearsal](https://github.com/joshrotenberg/fino/issues/130#issuecomment-7682611204) used a copied executable to read existing history. The full installation is required when starting a new review.

This example uses the original head of [PR #29](https://github.com/joshrotenberg/fino/pull/29), including after the PR has merged.

```sh
review_base=7dd560d0e861cc1a3ff5f64a2768dc38cb4a441a
review_head=2aa6d86a3c12a317ef5a9fd1fb383bd09ad84180
review_checkout=/absolute/path/to/fino-pr29-review
git worktree add --detach "$review_checkout" "$review_head"
fino scripts/pr-review.luau "$review_checkout" 29 "$review_base" "$review_head"
```

A completed review prints one JSON line with the PR, base, head, provider, and an outcome of `findings` or `clear`. Each finding carries severity, title, detail, and a repository-relative file and line verified against the pinned head. Save or pass this line to the review owner. To verify a fix, repeat with its new exact head. The script writes no GitHub comments. An incorrect checkout, a failed or timed-out provider, and an invalid report all fail without publishing a review. Fino owns the direct reviewer process and the temporary launch directory, including the schema and result files. The caller owns the detached checkout. The default review deadline is five minutes. To override the executable and deadline, append the Codex executable and timeout in seconds. A bare executable name uses PATH. A relative path with a slash resolves from the directory where you invoked Fino.

Run the synthetic verifier without provider credentials. It exercises the Fino CLI against a real local Git history and verifies positive and negative report delivery, direct-child reaping, and temporary-file cleanup.

```sh
cargo build --locked -p fino --bin fino
python3 -B scripts/verify-pr-review.py --fino target/debug/fino
```

#### Resume a review from SQLite

With a SQLite-enabled Fino binary and Codex CLI 0.176.0, pass `--journal` and a new database path outside the subject. The reviewer uses the same pinned diff, read-only settings and report validation. This mode retains the Codex thread in the caller's provider profile and stores full review history, including tool output, in the journal.

```sh
journal="$scratch/review.sqlite3"
fino scripts/pr-review.luau --journal "$journal" "$review_checkout" 29 "$review_base" "$review_head"
fino scripts/pr-review.luau --resume "$journal" "$review_checkout"
fino scripts/pr-review.luau --resume "$journal" "$review_checkout"
```

Use an existing private directory for `scratch`. The POSIX runner claims one new database file and rejects leftover SQLite sidecars before starting Codex. It holds an exclusive SQLite lock on the same file from receipt inspection through the final page commit. A competing process sees a busy database and can retry after the owner exits. Keep the journal and its sidecars at the same paths while a consumer is active.

The first command validates the receipt from one Codex exec, records its thread ID, resolves its unique completed turn, and commits the first item and continuation. It verifies the provider’s terminal item against the saved receipt and prints the usual JSON report and exits. Before opening SQLite, a fresh consumer resolves the supplied checkout and rejects a journal inside it or with multiple hard links. It checks the original physical checkout path, full commit range and receipt using a private temporary copy of the database and its recovery files while competing SQLite commits are excluded. This can require temporary disk space comparable to the journal. After checking them against the clean detached subject, it imports the remaining history through a new Codex app-server. It checks the saved result against the provider's current final message before committing the terminal page, including on a zero-item retry, prints the review on stdout, and reports the import count on stderr. A subsequent resume imports zero items. The exec reader accepts compact newline-delimited events from Codex CLI 0.176.0. Identity and status records must fit 4 KiB. Larger item records can be streamed and discarded when the JSON object starts with its `type` key and an `item.*` event name. A different oversized format fails the review before receipt persistence. Each native history reply must fit Fino’s 16 MiB JSON document limit. A restart requires the same provider history and pinned checkout. It can recover after losing the first Fino process and its app-server. An absent receipt, ambiguous turn, rejected continuation, or mismatched result fails the command. Resume never starts a model turn. A failure before the initial review receipt is saved leaves a reserved journal and requires explicit investigation.

Run the live acceptance check on a pinned review. It launches one real reviewer, then restricts restarted consumers to history reads. It verifies the approval policy in the provider’s retained turn context and applied thread settings and checks that the turn ran read-only. It compares every ordered item against a separate `thread/read` request and checks the result and unchanged journal on retry.

```sh
python3 -B scripts/verify-pr-review-journal.py --kill-after-checkpoint --fino target/debug/fino \
  --checkout "$review_checkout" --pr 29 --base "$review_base" --head "$review_head"
```

Qualify the end-to-end workflow from a clean checkout using Fino and its declared provider prerequisites. Use Fino's review runner in contributor workflows and automations. [Accept the milestone in #23](https://github.com/joshrotenberg/fino/issues/23)
