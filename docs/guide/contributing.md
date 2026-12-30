# Work on Fino

The [contributor guide](../../CONTRIBUTING.md) covers the checkout, the build and the checks. The runtime is in `crates/fino`. The optional Lua source converter is in `crates/fino-convert`.

```sh
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
```

On Unix, the relocated-terminal tests use Python 3 to drive a pseudoterminal.

## Records and plans

These pages describe the project itself. They stay in the repository and are not part of this book.

- [Runtime roadmap](../runtime-plan.md): Lune and Lute compatibility, Bun-style workflows and agent namespaces.
- [Runtime compatibility](../runtime-compatibility.md): measured comparisons with Lune and Lute.
- [Runtime qualification](../runtime-qualification.md): release checks and their results.
- [Agent tooling](../agent-tooling-spec.md): the review and implementation launchers.
- [Pull request review queue](../pr-review-queue.md): see which Fino pull requests need attention and check a decision against the current commit.
- [MCP tool search and isolated execution](../mcp-consumers.md): results of an earlier experiment with published MCP tools.

## History

Fino began as a Fennel runtime. That prototype and its guides are kept at the tag [checkpoint/pre-luau](https://github.com/joshrotenberg/fino/tree/checkpoint/pre-luau). Taro is a separate Lisp-to-Luau compiler whose output can use the Fino runner and libraries. [Language boundary and history](../runtime-plan.md#language-boundary)

## This book

The pages are the Markdown files in `docs` that [`docs/SUMMARY.md`](../SUMMARY.md) lists. [`site/book.toml`](../../site/book.toml) builds them with mdBook.

<!-- sample: skip="it needs mdbook and mdbook-lint, and the docs job in CI runs the same commands" -->

```sh
cargo install --locked mdbook@0.5.4 mdbook-lint@0.17.0
mdbook build site
mdbook-lint lint README.md docs crates/fino/examples/cookbook/README.md
```

The build runs `fino` as a preprocessor, so put a Fino built from this checkout on `PATH`. A test runs or checks every sample that does not state a reason to skip it. [How to mark a sample](../../crates/fino/tests/docs/README.md)
