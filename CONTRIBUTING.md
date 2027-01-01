# Contributing to Fino

## Build and run a Luau example

Start at the root of a Fino checkout with Rust, Cargo and a native C/C++ toolchain that supports C++17. The local qualification used Rust 1.100.1. Cargo builds the Luau VM and analyzer into the runner. [Runtime qualification](docs/runtime-qualification.md)

```sh
cargo build --locked -p fino
cargo run --quiet --locked -p fino -- check crates/fino/examples/runtime-compat/fino-toml-encode.luau
cargo run --quiet --locked -p fino -- crates/fino/examples/runtime-compat/fino-toml-encode.luau
```

The check succeeds silently. The script encodes a configuration, decodes it again, and prints `configuration round trip`.

On x86-64 GNU/Linux the [build script](crates/fino/build.rs) links the compiler's `libstdc++.a` and `libgcc_eh.a` into the `fino` binary, because loading the shared copies adds about 0.5 ms to every start. Without those archives the binary uses the shared libraries. Set `FINO_DEFAULT_LINK=1` or `FINO_DEFAULT_LINK=true` to leave the link alone, for example for a distribution package or with a toolchain whose C++ runtime is libc++. Any other value keeps the static link. Tests, examples and embedders always link the default way.

The build script also compiles each `crates/fino/stdlib/*.luau` file to bytecode with the Luau compiler that the VM links, and the `fino` command loads that in place of the source. A unit test in `src/stdlib.rs` compares the bytecode with what the VM compiles, so a new standard module file needs its entry in that file before the test passes. The compiler runs on the machine that builds, so a build for another target needs a C++ compiler for the host as well as one for the target. Both the build and the command take their compiler options from [one function](crates/fino/src/stdlib/compiler.rs). The script runs again when a standard module changes, and then keeps the analyzer library it compiled before unless the script, the analyzer's sources or the compile commands changed. Build the runner to install with `cargo build --locked --profile dist -p fino`; it is a third smaller than a `--release` build and takes about twice as long to build. [`.cargo/config.toml`](.cargo/config.toml) compiles Luau without its internal assertions in both when Cargo runs inside this checkout. Debug builds keep them, and so do builds with `LUAU_CXXFLAGS` set in the environment to anything without `-DNDEBUG`.

## Find the code

- [crates/fino](crates/fino) contains the active Luau CLI and Rust library. A downstream Rust project should point its Cargo path dependency at this member. Keep the checkout layout intact. Fino’s [build script](crates/fino/build.rs) reads the repository’s Cargo.lock to identify its bytecode ABI and compiles the [vendored Luau analyzer](vendor/luau-analysis).
- For a built-in module, start with its typed API in [stdlib](crates/fino/stdlib). For example, [trace `@fino/toml`](docs/runtime-namespaces.md#trace-a-built-in-module) from its [Luau declaration](crates/fino/stdlib/toml.luau) to its [Rust implementation](crates/fino/src/toml.rs). The [module registry](crates/fino/src/stdlib.rs) supplies identities and source to the checker, loader and bundler. For modules that use host capabilities, follow the [namespace and provider contract](docs/runtime-namespaces.md).
- [Integration tests](crates/fino/tests) exercise the CLI and Rust host. They share runnable [examples](crates/fino/examples), including the pinned [runtime compatibility fixtures](crates/fino/examples/runtime-compat). Repository tools such as the [PR queue](scripts/pr-review-queue.luau) live under `scripts/`.
- The optional [fino-convert crate](crates/fino-convert) handles Lua source conversion.
- The [fino-playground crate](crates/fino-playground) is the WebAssembly build for the documentation site.

## Propose a namespace

Describe the workload and the closest existing API or package. You can open a proposal while the implementation and placement are still open questions. [Decision criteria](docs/runtime-namespaces.md#proposing-a-namespace) · [Namespace proposal form](https://github.com/joshrotenberg/fino/issues/new?template=namespace-proposal.yml)

## Describe a module

The pages in [docs/reference](docs/reference/README.md) and the output of `fino doc`, with or without `--json`, are generated. Signatures come from the declarations in `crates/fino/stdlib`, and the text comes from `crates/fino/reference/<module>.md`. Edit those files, then regenerate and test:

```sh
cargo run --locked -p fino --example reference
FINO_REFERENCE_MODULE=fs cargo test --locked -p fino --features mcp,sqlite --test reference
```

The first command also lists every name that has no text yet. The variable limits the example runs to one module. Copy the form of [fs.md](crates/fino/reference/fs.md):

- The file starts with a summary paragraph. Its first sentence appears in the list of modules.
- `## read` describes an exported function or value: what it does, defaults, units, limits and what it raises. Its first sentence appears in the page's list. One or more examples follow.
- `## type Metadata` describes a type, followed by one ``- `size`: text`` line for each member. The generator lists the types that need this.
- Write `## decode(text)` or ``- `signal(name)`: text`` when the declaration leaves out parameter names. Write `<!-- returns: string -->` under the heading when it leaves out the result type, or `<!-- type: T -->` for a value. State the exact type. The test refuses `any`, `unknown` and a type that is wider or narrower than what the checker infers.
- An example is a complete strict script in a `luau` block, followed by its exact output in a `text` block. The test runs `fino check` and `fino` on each one in an empty directory. Other block languages and indented blocks are refused, because nothing would test them.
- Before the script, a block such as `text file=data/names.txt` creates an input file and `text stdin` supplies standard input. After the output, `text stderr` states the expected standard error.
- The `luau` line accepts `args="--count 2"`, `status=2` for a script that must end with that exit status, `features=sqlite`, `features=mcp` and `platforms=unix` (or `linux`, `macos`, `windows`, separated by commas). `platforms` also needs `reason="..."`, which says why the example cannot run elsewhere. `no-run="reason"` limits the test to `fino check`. The page shows each of these to the reader.
- `<!-- internal -->` on the first line marks a module that scripts do not call. Its page needs only the summary.

`PENDING` in [tests/support/reference.rs](crates/fino/tests/support/reference.rs) names the modules whose text is not finished. Remove a module from it when its text is complete.

## Check your change

Check changes locally before you push. [CI](.github/workflows/ci.yml) runs the formatter and clippy on Linux for every pull request. It runs the test suite and checks the cookbook scripts on Linux and macOS, and on Windows without blocking. Run the integration target for the behavior you changed. For the TOML example above, the target checks the strict Luau API and runs the same fixture through the CLI and an embedded VM.

```sh
cargo test --locked -p fino --test toml
cargo fmt --all -- --check
cargo clippy --locked -p fino --all-targets -- -D warnings
```

Those commands are for quick iteration. Before every push, run the full set in [AGENTS.md](AGENTS.md#checks-before-every-push), which names the `mcp` and `sqlite` features. Both are on by default. `lua-conversion`, for the converter integration, is off. For a build without MCP and SQLite, use `--no-default-features --features host`. A change to code that the library has without `host` also needs `cargo clippy --locked -p fino --lib --no-default-features -- -D warnings` and `cargo test --locked -p fino --lib --no-default-features`, both also with `--features files`. Keep `--lib`: the integration tests and examples need `host`. [Cargo features](crates/fino/Cargo.toml)

The JSON, TOML, YAML and CSV modules are run against public conformance suites, which stay outside the repository. The first command fetches them at their pinned commits and needs Git and a Unix system. [The test](crates/fino/tests/conformance.rs) lists each known failure with a reason, and it fails when the list and the results differ.

```sh
target/debug/fino scripts/parser-suites.luau target/parser-suites
FINO_PARSER_SUITES="$PWD/target/parser-suites" cargo test --locked -p fino --test conformance -- --include-ignored --nocapture
```

The test suite also decodes mutated documents for about a second. For a longer run with a new seed, set the seconds for each test. [Settings](crates/fino/tests/parser_fuzz.rs)

```sh
FINO_FUZZ_SECONDS=60 FINO_PARSER_SUITES="$PWD/target/parser-suites" cargo test --release --locked -p fino --test parser_fuzz -- --nocapture
```

A change to `@fino/json` has two decoders and two encoders to keep in step. The unit tests compare them on generated documents and on every `.json` file in the checkout. To compare them on documents of your own as well, name the files or directories in `FINO_JSON_CORPUS`, separated the way `PATH` is. Each `.json` file under them is decoded both ways, and each value that decodes is encoded both ways.

```sh
FINO_JSON_CORPUS=/path/to/corpus:/path/to/another cargo test --locked -p fino --lib json:: -- --nocapture
```

## Change the documentation

The pages of the site are the Markdown files that [docs/SUMMARY.md](docs/SUMMARY.md) lists. One test runs or checks every fenced sample in them and in the README. Another checks the links in all Markdown files. Add a new page to `docs/SUMMARY.md`. [How to mark a sample](crates/fino/tests/docs/README.md)

```sh
cargo test --locked -p fino --features mcp,sqlite --test docs --test docs_links -- --nocapture
```

CI also builds the site with mdBook 0.5.4 and runs mdbook-lint 0.17.0 with the rules in [.mdbook-lint.toml](.mdbook-lint.toml). The build runs `fino` from `PATH`.

```sh
cargo install --locked mdbook@0.5.4 mdbook-lint@0.17.0
mdbook build site
mdbook-lint lint README.md docs crates/fino/examples/cookbook/README.md
```

A push to `main` deploys the site to GitHub Pages with [pages.yml](.github/workflows/pages.yml). Without Pages in the repository settings, that workflow deploys nothing and says so in its summary.

### The playground

The [playground](docs/playground.md) and the Run buttons need the WebAssembly build. Without it the site builds as before and has no buttons. It takes the Rust target `wasm32-unknown-emscripten`, Node, and [Emscripten 4.0.23](.github/actions/emsdk/action.yml) with `emcc` on `PATH`. The notices need Python 3.11 and the Rust toolchain `1.100.1`.

```sh
rustup target add wasm32-unknown-emscripten
fino scripts/playground.luau build
fino scripts/playground.luau notices
cargo test --locked --manifest-path crates/fino-playground/Cargo.toml --target-dir target -- --include-ignored --nocapture
fino scripts/playground.luau samples
mdbook build site
fino scripts/playground.luau install target/site
```

`build` also writes the version of `fino` into the lock file of the crate, because a release changes only the root `Cargo.lock`. Commit that change when you see it. Every other difference from the lock file still stops the build.

`notices` generates the [third-party notices of the module](crates/fino-playground/web/THIRD-PARTY-NOTICES.txt) again and fails when they differ from the file, which the playground page links to. A changed text needs a new approval by the maintainer. [How the notices are made](release/notice-draft/README.md#the-browser-playground)

`samples` runs the samples of the pages in the module. One gets a button when it ends with the status and the output that its page shows, or the output of the `fino` command, and prints something. A sample that should work but gives another result fails the command, unless it is one of the few that the script counts as known. The [browser test](crates/fino-playground/web/browser-test.mjs) then presses every button. It needs Chrome and Playwright, which [playground.yml](.github/workflows/playground.yml) installs. That workflow runs when one of the files involved changes, and it is not a required check.

## Commits and pull request titles

Use a lowercase type, a scope and a short description for each commit subject, PR title and issue title. For example, `docs(agents): add contributor and agent guides`. Name a branch `type/short-description`. [Types and scopes](AGENTS.md#commit-style) Mark a breaking change with `!` before the colon. A `BREAKING CHANGE:` footer can describe the change but does not replace the `!`. Pull requests are squash merged, and the PR title becomes the commit subject. [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/)

## Hand off an assigned implementation issue

The coordinator assigns one owner to an issue before dispatch. The owner records the agreed scope on the issue and claims it with a draft PR from an empty commit, as described in [AGENTS.md](AGENTS.md#issues-branches-and-pull-requests). The dispatching parent runs the shipped Fino launcher from trusted `main`, passing the operator’s scoped prompt and a fresh, reserved Git worktree. The worker implements that prompt in one turn and returns its result to the parent. [Launcher command and prerequisites](crates/fino/examples/codex-implementation/README.md)

Before launch, verify the provider-owned named profile for that exact worktree. It must limit writes to the checkout, protect its `.git` file and shared Git metadata, exclude extra temporary write grants, restrict network access and use approval policy `never`. Before accepting the changes, verify the native thread ID, its single completed turn ID and both retained policy records. [Receipt verification](crates/fino/examples/codex-implementation/README.md#verify-the-retained-turn-and-policy)

The parent runs the checks, pushes the commits to the claimed draft PR, marks it ready and records the verified IDs and PR link on the issue. An independent read-only Fino reviewer checks the pinned PR head. The coordinator decides how to resolve findings, and when to merge within the [merge rules](AGENTS.md#issues-branches-and-pull-requests). For a recoverable review, use a SQLite-enabled Fino and pass `--journal` with a new database path outside the subject worktree on the initial invocation. [Recovery commands](docs/agent-tooling-spec.md#resume-a-review-from-sqlite) · [Staged queue and recovery rehearsal in #130](https://github.com/joshrotenberg/fino/issues/130#issuecomment-7682187275)

## Request review

Open a focused PR with the issue link, the behavior changed and the local checks you ran. From a separate trusted Fino checkout on Unix, run the independent reviewer with Git, Fino and an authenticated Codex CLI available. Supply a clean, detached worktree at the exact PR head and the full SHA of the merge base with the target branch.

```sh
fino scripts/pr-review.luau "$review_checkout" "$pr_number" "$base_sha" "$head_sha"
```

The optional fifth and sixth script arguments override the Codex executable and the deadline in seconds, at most 1800. On success, record the JSON report’s base, head and findings or explicit clearance in the PR. A nonzero exit means the review did not complete. After substantive fixes, repeat at the new head. [Worked example and prerequisites](docs/agent-tooling-spec.md#run-an-independent-review)
