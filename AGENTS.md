# Working on Fino

- Start with [CONTRIBUTING.md](CONTRIBUTING.md) for the checkout layout, build, example and local checks. Scope each branch and PR to its issue. Follow the [commit and PR title convention](CONTRIBUTING.md#commits-and-pull-request-titles).
- When dispatching an implementation worker, follow the [assigned issue handoff](CONTRIBUTING.md#hand-off-an-assigned-implementation-issue). If you are the dispatched worker, implement the scoped prompt directly in your reserved worktree and return the result to the parent.
- Work on the Luau runtime in `crates/fino/`. For a namespace change, follow its typed Luau module, Rust implementation where applicable, and entry in `src/stdlib.rs` within that crate. Exercise the public entry points affected by the change using the crate's examples and integration tests.
- Run Fino’s independent PR reviewer against a clean, detached worktree at the exact head. Include the diff base, reviewed head, scope and local check results in the handoff. Deliver the reviewed head, findings or clearance, and any follow-up verification to the maintainer handling the merge. [Review handoff](CONTRIBUTING.md#request-review)
