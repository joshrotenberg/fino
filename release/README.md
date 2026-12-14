# Fino 0.1.0 candidate rehearsal

The manual [release candidate workflow](../.github/workflows/release-candidate.yml)
checks the dispatch SHA on macOS 15 arm64 and Ubuntu 24.04 x86_64. Both lanes
run the default package tests and the selected release-feature tests. macOS
also verifies the pinned Lune and Lute archives and runs the compatibility
comparison. [Compatibility pins](../docs/runtime-compatibility.md#release-pins)

Each lane retains its revision, runtime report, and installed runner and
standalone measurements. After both lanes pass, the workflow verifies their
archive digests and stores both archives and one `SHA256SUMS` as a workflow
artifact. Windows has its own compatibility lane in the
[runtime qualification workflow](../.github/workflows/runtime-qualification.yml).

## Local rehearsal

Use Python 3.11 or newer and a native Rust 1.100.1 toolchain. From the
checkout root, build the release runner and exercise a staged copy.

```sh
cargo +1.100.1 build --locked --release -p fino --bin fino --features mcp,sqlite
python3 release/candidate.py --runner target/release/fino
```

The smoke uses a temporary installation, home and empty PATH directory outside
the checkout. It checks the example, project task, checker diagnostics,
ordinary Luau, interactive interruption, MCP discovery and invocation, and SQLite.
It builds the bundled example in source and bytecode formats, removes the staged
runner and author source, then launches each relocated app four times. Reports
show the first launch and the next three separately with normal OS caches.

## Archive inputs

Generate the [target-specific third-party notice drafts](notice-draft/README.md) to trace texts, sources and native evidence.

Packaging requires the approved project `LICENSE` at the checkout root and the
reviewed notices for the selected feature set at `release/notices/macos-arm64.txt`
or `release/notices/linux-x86_64.txt`. Both files must be nonempty regular files
matching the checked-in revision. Until both inputs land for a target, a candidate
dispatch will fail at its packaging step. Use the local staged-runner command
above to exercise the release features while those inputs are pending. License and notice review belongs to the
[release checklist](https://github.com/joshrotenberg/fino/issues/137).

```sh
python3 release/candidate.py --runner target/release/fino --output /path/to/new-candidate-directory
```

The helper checks archive paths, file modes, and contents, then runs the installed
smoke from the extracted directory before writing the archive and its checksum to
the fresh output directory. For a disposable staging test, add
`--fixture-inputs /path/to/disposable-inputs` with the same relative license and
notice paths outside the checkout. This option is for local fixtures only.
