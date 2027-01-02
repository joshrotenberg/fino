# Working on Fino

These rules apply to every change, whether a person or an agent makes it. [CONTRIBUTING.md](CONTRIBUTING.md) has the build steps and the longer procedures.

## What Fino is

Fino is a general-purpose Luau runtime with a lean toward agent tooling. The goal is a fast, single-binary runtime that people and agents reach for by default for everyday scripts, the way Babashka is used for Clojure. Judge a proposal by whether it makes a small script shorter, clearer or more dependable.

## Layout

- Active code is in `crates/fino` (CLI, REPL, Rust library, standard library), `crates/fino-convert` (optional Lua source conversion) and `crates/fino-playground` (the WebAssembly build for the documentation site).
- A namespace has a typed Luau module in `crates/fino/stdlib` and an entry in `crates/fino/src/stdlib.rs`. A namespace that needs the operating system also has a Rust provider in `crates/fino/src`. Change the parts a namespace has together.
- Runnable examples are in `crates/fino/examples`. Start with the [cookbook](crates/fino/examples/cookbook). Integration tests are in `crates/fino/tests`.
- The live roadmap is [docs/runtime-plan.md](docs/runtime-plan.md).

## Issues, branches and pull requests

- Never commit to `main`. All work lands through a pull request.
- Every change has an issue. Check for an existing issue and an open pull request before starting.
- The owner claims an issue before implementation starts: create the branch, add an empty commit, push, and open a draft pull request whose body is the plan and which closes the issue.

  ```sh
  git checkout -b <type>/<short-description>
  git commit --allow-empty -m "chore(<scope>): start work on #<issue>"
  git push -u origin HEAD
  gh pr create --draft --title "<type>(<scope>): <description>" --body "<plan>. Closes #<issue>."
  ```

- A dispatched builder does not claim, push or publish. It implements in the worktree it was given and returns the result. The owner or dispatching parent holds the claim and publishes the commits.
- Keep each branch and pull request to its issue. File a new issue for anything else you find.
- Update the pull request body when the plan changes. Mark it ready only when the checks below pass.
- Pull requests are squash merged. The pull request title becomes the commit subject on `main`.
- The maintainer decides when to merge. Do not merge your own pull request unless the maintainer asks or the next rule allows it.
- A pull request can merge without a separate go-ahead when it has passed the [checks](#checks-before-every-push), the required CI jobs and [review](#review). A breaking change, an open API decision, a release, a pull request from an outside contributor and everything under [Ask first](#ask-first) wait for the maintainer. A breaking pull request needs the `!` marker in its title and a body that says what to use instead.

## Commit style

Use Conventional Commits for commit subjects, pull request titles and issue titles. Always include a scope.

- Format: `type(scope): description`, lowercase, imperative, no trailing period.
- Branch names use the same types as `type/short-description`, without a scope, because Git does not allow a colon in a branch name.
- Types: `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`.
- Scopes for tools: `cli`, `repl`, `check`, `build`, `tasks`, `test`, `mcp`, `agent`, `embed`, `convert`, `release`, `ci`, `agents`, `cookbook`.
- Scopes for the standard library: the module name, such as `fs`, `process`, `http`, `json`, `sqlite` or `task`. Use `stdlib` for a change across modules.
- Mark a breaking change with `!` before the colon, so the marker survives the squash merge. A `BREAKING CHANGE:` footer may describe it but does not replace the `!`.

## Checks before every push

Run these from the repository root and push only when they pass.

```sh
cargo fmt --all -- --check
cargo clippy --locked -p fino --all-targets --features mcp,sqlite -- -D warnings
cargo test --locked -p fino --features mcp,sqlite
```

- When a change touches `crates/fino-convert` or the conversion paths, add `lua-conversion` to the feature list and also run `cargo test --locked -p fino-convert`.
- Run `fino check` on every Luau file you add or change. Pass `--mcp` before `check` for a file that imports `@fino/mcp`. A fixture that is meant to fail the checker is exempt when a test asserts its diagnostic.
- Report the checks you ran and their results in the pull request. Say which checks you did not run.

## Authorship

- Commit as the configured Git user. Never change the author or committer.
- Do not add `Co-Authored-By` or any other author trailer.
- Do not add AI attribution or a generated-by footer to commits, pull requests or issues.

## Writing

These apply to commits, pull requests, issues, the README, docs and code comments.

- No em dashes.
- State facts. Describe what changed and why, and leave judgment to the reader. No marketing tone.
- Give a reproduction for every bug and every claim about behavior: the command and what it printed.
- Do not put credentials, tokens, local paths or machine names in the repository, an issue or a pull request. The repository is public.
- Provider thread and turn IDs are allowed where the [handoff procedure](CONTRIBUTING.md#hand-off-an-assigned-implementation-issue) asks for them. Do not post any other session identifier or transcript.

## Code conventions

- Public names in the standard library use `snake_case`: functions, option keys and result fields. Protocol keys keep the spelling their protocol defines. [`tests/stdlib_naming.rs`](crates/fino/tests/stdlib_naming.rs) rejects a hyphenated key in the shipped modules.
- Write Luau in strict mode (`--!strict`).
- Use a new API in a strict Luau example before treating it as supported, and cover it with an integration test.
- Put operating-system work, cancellation and resource ownership in Rust providers. Keep pure library code in Luau.
- Write Fino's own project tooling as a Fino Luau script run with `fino`, as [`scripts/pr-review.luau`](scripts/pr-review.luau) is: review runners, verification, release and repository automation. When Fino cannot do the job, name the gap and file or reference an issue for it before using another tool.
- Do not add a dependency without stating its license and why the standard library or an existing dependency does not cover the need.

## Review

- An independent reviewer checks every pull request at its exact head, from a clean detached worktree. The provided reviewer is `scripts/pr-review.luau`. [Review procedure](CONTRIBUTING.md#request-review)
- Record each round on the pull request: diff base, reviewed head, findings or clearance, and the local check results.
- P0, P1 and P2 findings block the merge. Fix them and review the new head.
- The owner may waive a P3 finding. Record each waived finding and the reason on the pull request.
- Example scripts and documentation are held to correctness and clarity, not to library-grade input hardening. Say so when waiving such a finding.

## Roles

- **Maintainer.** Sets direction, approves releases and repository settings, and decides merges, apart from those [that can merge without a separate go-ahead](#issues-branches-and-pull-requests).
- **Owner.** Scopes issues, assigns work, resolves review findings and recommends merges.
- **Builder.** Implements one scoped issue on its branch and returns the result to the owner. [Handoff procedure](CONTRIBUTING.md#hand-off-an-assigned-implementation-issue)
- **Reviewer.** Reviews a pinned head read-only and reports findings or a clearance.

## Ask first

Get the maintainer's explicit approval before any of these:

- Deleting a branch you did not create, closing another person's issue, or force-pushing.
- Changing repository settings, branch protection, secrets or workflow permissions.
- Publishing a release, a tag or a package. Merging a pull request from a branch that starts with `release-plz-` does all three. [Release steps](release/README.md)
