# Run one Codex implementation turn

This example sends one
operator-written prompt to `codex exec` in a clean linked Git worktree and
prints a JSON receipt when the CLI reports a completed turn. The operator
reviews the resulting working tree and owns any commit or publication.

## Prerequisites

- Use a Unix shell, Git with linked worktree and `rev-parse --path-format`
  support, Fino 0.1.0 and Codex CLI 0.176.0 on `PATH`.
  Use only absolute, trusted directories outside the implementation worktree
  on `PATH`. Use the provider's normal authentication and retained session storage.
- Before launching, have the provider owner confirm the **existing named
  managed permissions profile** for the exact canonical worktree path.
  It must confine tool writes to that worktree, protect its `.git` file
  and shared Git metadata, and restrict tool network access. Exclude extra
  temporary-directory write grants. Use an environment with no configured
  MCP servers or other extra tools, including in trusted project config.
  The launcher reads no credentials and leaves provider configuration in place
  so Codex can resolve the named profile.
- Run the example from a separate, trusted Fino checkout. Create a fresh
  linked implementation worktree with trusted project configuration and a
  normal, fully populated index, including in any initialized submodules.
  Reserve the worktree for the worker while running the example. After reading the prompt, the launcher requires clean Git status, including untracked files and
  dirty submodules. Git status can hide changes under a sparse checkout
  or entries marked assume-unchanged or skip-worktree. Use a checkout
  without these index flags (in `git ls-files -v`, a lowercase tag or
  `S` marks such an entry). Keep pre-existing ignored artifacts out of
  the worktree. Store the prompt and receipt outside it.

From the Fino checkout root, use absolute paths for the subject repository,
new worktree, prompt file and receipt file. For a source build, follow the
[build instructions](../../../../CONTRIBUTING.md#build-and-run-a-luau-example)
and use `target/debug/fino` in place of `fino`. Set `profile` to the
provider-owned profile name confirmed for that worktree.

```sh
git -C "$subject_repo" worktree add --detach "$checkout" HEAD
fino crates/fino/examples/codex-implementation/main.luau \
  "$checkout" "$profile" "$prompt_file" > "$receipt_file"
```

Use `-` as the prompt argument to read stdin through EOF, for example
`"$checkout" "$profile" - < "$prompt_file" > "$receipt_file"`. Both input
forms pass the original bytes, including line breaks and trailing whitespace.
Supply nonblank prompt text up to 1 MiB. Scope the task in the prompt and state
that the operator handles review and publication.

The launcher requests approval policy `never` at both CLI levels, disables
both multi-agent features, apps, plugins, hooks and web search, and ignores Codex
rules. The Codex subprocess has an eight-minute deadline. An optional fourth
argument sets a shorter deadline in milliseconds. A deadline, output-limit
failure, nonzero child exit, partial stdin transfer or missing completion
causes a nonzero Fino exit without a success receipt. Inspect the worktree
after failures because changes made before interruption can remain.

## Verify the retained turn and policy

The receipt's `thread_id` comes from `thread.started`. The launcher checks
for one `turn.started` and a final `turn.completed` on that fresh thread.
Codex 0.176.0 exec JSONL omits the native turn ID. The receipt's
`requested_profile` records the operator argument. Verify the native turn
ID and effective settings using Codex's retained history before accepting
the result.

With the same Codex CLI and session store, run `codex app-server --disable plugins`
over stdio. Send each JSON-RPC message as a single line. Wait for the successful
response with ID 1 before sending the next two lines. Substitute the receipt's
thread ID in the last line.

```jsonl
{"id":1,"method":"initialize","params":{"clientInfo":{"name":"fino-implementation-receipt","version":"0.1.0"},"capabilities":{"experimentalApi":true}}}
{"method":"initialized"}
{"id":2,"method":"thread/read","params":{"threadId":"THREAD_ID_FROM_RECEIPT","includeTurns":true}}
```

In response 2, verify that `result.thread.id` matches the receipt and
`result.thread.cwd` is the canonical worktree path. Require exactly one entry
in `result.thread.turns` and require its `status` to be `completed`. Its
`id` is the native turn ID. Perform the lookup before resuming the thread so
the single-turn check can identify the original run. Close app-server stdin
after the read.

Read the rollout JSONL at `result.thread.path` locally. Compare both records
against the provider's confirmed policy.

- In the `turn_context` record whose `payload.turn_id` matches the native
  turn ID, inspect `payload`. Check the workspace-write sandbox, disabled
  sandbox network access, and the `exclude_tmpdir_env_var` and
  `exclude_slash_tmp` flags in `sandbox_policy`.
- In the `event_msg` record with `payload.type` equal to
  `thread_settings_applied` and matching `payload.thread_id`, inspect
  `payload.thread_settings`. Check that `runtime_workspace_roots` contains
  only the assigned worktree.
- In both settings objects verify the canonical `cwd`, `approval_policy`
  equal to `never`, and `active_permission_profile.id` equal to the
  requested name. Check the effective `permission_profile.file_system`
  type and entries for restricted access with writes confined to the
  worktree and Git metadata protected. Check
  `permission_profile.network` for `restricted`. A display of
  `managed` describes the profile type. Missing records, an ambiguous
  turn, or a settings mismatch leave the receipt unverified.

## Credential-free check

From a clean Fino checkout root with Python 3, Git and Fino on `PATH`,
run the check below. The check creates a disposable local
repository and uses a peer on PATH in place of Codex. It checks CLI
arguments, file and stdin bytes, the thread receipt, nonzero exit,
incomplete input and completion, and the deadline.

```sh
python3 crates/fino/examples/codex-implementation/verify.py "$(command -v fino)"
```
