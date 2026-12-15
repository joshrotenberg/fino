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
