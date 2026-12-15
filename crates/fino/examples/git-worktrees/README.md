# Git worktree inventory

Use a Unix Fino runner and Git on `PATH` with support for `worktree list --porcelain -z`. Run these commands from the Fino checkout root.

```sh
cargo build --locked -p fino
dir=crates/fino/examples/git-worktrees
target/debug/fino check "$dir/report.luau"
target/debug/fino check "$dir/worktrees.test.luau"
target/debug/fino test "$dir/worktrees.test.luau"
target/debug/fino "$dir/report.luau" .
```

Pass a repository directory or omit it to use the current directory.
`worktrees.list(ctx, root)` runs only `git --no-optional-locks worktree list --porcelain -z`.
The CLI prints a JSON array in Git order. Each row has a path and a kind
(`branch`, `detached` or `bare`). Non-bare rows include the full HEAD object ID.
Branch rows include the full ref. The `locked` and `prunable` booleans are
independent of the optional `lockReason` and `pruneReason` strings.

`worktrees.parse(bytes)` preserves raw path bytes, including spaces and newlines.
If a path or other string contains invalid UTF-8, JSON encoding fails.
The fixture suite runs without invoking Git.

## Check which worktrees are clean

On Unix with Git 2.36 or newer, the readiness report combines the inventory with the [Git status parser](../git-status/status.luau).

```sh
target/debug/fino check "$dir/readiness.luau"
target/debug/fino test "$dir/readiness.test.luau"
target/debug/fino "$dir/readiness.luau" .
```

Each JSON row wraps the original inventory record in `worktree` and adds
`health`. A clean or dirty checkout also reports `dirtyCount`, the number of
Git status records. Bare and prunable entries skip status. A missing or
replaced checkout is marked unavailable if Git cannot confirm both its root
and common Git directory, or the private Git directory does not point back to
the linked checkout. The report sets the Git directory from disk and ignores
inherited `GIT_COMMON_DIR`, `GIT_INDEX_FILE` and `GIT_WORK_TREE`.

Use this report with repositories you trust. The scan disables Git's status
filesystem monitor. Other Git configuration can still affect subprocesses.
The commands read separately, so the result describes observations made during
the scan. A provider error or a status failure after the checkout check stops
the report.
