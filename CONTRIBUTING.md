# Contributing to Fino

## Build and run a Luau example

Start at the root of a Fino checkout with Rust, Cargo and a native C/C++ toolchain that supports C++17. The local qualification used Rust 1.100.1. Cargo builds the Luau VM and analyzer into the runner. [Runtime qualification](docs/runtime-qualification.md)

```sh
cargo build --locked -p fino
cargo run --quiet --locked -p fino -- check crates/fino/examples/runtime-compat/fino-toml-encode.luau
cargo run --quiet --locked -p fino -- crates/fino/examples/runtime-compat/fino-toml-encode.luau
```

The check succeeds silently. The script encodes a configuration, decodes it again, and prints `configuration round trip`.

## Find the code

- [crates/fino](crates/fino) contains the active Luau CLI and Rust library. A downstream Rust project should point its Cargo path dependency at this member. Keep the checkout layout intact. Fino’s [build script](crates/fino/build.rs) reads the repository’s Cargo.lock to identify its bytecode ABI and compiles the [vendored Luau analyzer](vendor/luau-analysis).
- For a built-in module, start with its typed API in [stdlib](crates/fino/stdlib). For example, TOML has a [Luau declaration](crates/fino/stdlib/toml.luau) and a [Rust implementation](crates/fino/src/toml.rs). The [module registry](crates/fino/src/stdlib.rs) supplies identities and source to the checker, loader and bundler. For modules that use host capabilities, follow the [namespace and provider contract](docs/runtime-namespaces.md).
- [Integration tests](crates/fino/tests) exercise the CLI and Rust host. They share runnable [examples](crates/fino/examples), including the pinned [runtime compatibility fixtures](crates/fino/examples/runtime-compat). Repository tools such as the [PR queue](scripts/pr-review-queue.luau) live under `scripts/`.
- The top-level `src/`, `lua/`, `examples/` and `tests/` trees document the earlier Fennel runtime. The optional [fino-convert crate](crates/fino-convert) handles Lua source conversion for the current runtime. [Language history](docs/runtime-plan.md#language-boundary)

## Check your change

Check changes locally while hosted CI and public release work are deferred. Run the integration target for the behavior you changed. For the TOML example above, the target checks the strict Luau API and runs the same fixture through the CLI and an embedded VM.

```sh
cargo test --locked -p fino --test toml
cargo fmt --all -- --check
cargo clippy --locked -p fino --all-targets -- -D warnings
```

For changes shared across the runtime, run the wider `cargo test --locked -p fino` suite. The optional runtime features are `mcp` for MCP, `sqlite` for SQLite, and `lua-conversion` for the converter integration. For example, use `cargo test --locked -p fino --features sqlite --test sqlite` for the SQLite provider. [Cargo features](crates/fino/Cargo.toml)

## Commits and pull request titles

Use a lowercase type, an optional scope and a short description for each commit subject and PR title. For example, `docs: add contributor and agent guides`. Mark a breaking change with `!` before the colon or a `BREAKING CHANGE:` footer describing the change. When merging, use the PR title as the merge commit subject. [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/)

## Request review

Open a focused pull request with the issue link, the behavior changed and the local checks you ran. Include the base and head commit IDs. Request an independent read-only review through Due, or ask a maintainer to arrange it. Record the findings or explicit clearance in the PR and have substantive fixes reviewed at their new head.

Fino has run a read-only reviewer against a pinned PR. Due remains the independent review path while the full Fino-driven workflow is being qualified. [Fino review workflow](docs/agent-tooling-spec.md#run-an-independent-review) · [Workflow qualification](https://github.com/joshrotenberg/fino/issues/23)
