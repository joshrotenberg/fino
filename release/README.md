# Fino 0.1.0 candidate rehearsal

The manual [release candidate workflow](../.github/workflows/release-candidate.yml)
checks the dispatch SHA on macOS 15 arm64 and Ubuntu 24.04 x86_64. Both lanes
run the package tests without the default features and the selected release-feature tests. macOS
also verifies the pinned Lune and Lute archives and runs the compatibility
comparison. [Compatibility pins](../docs/runtime-compatibility.md#release-pins)

The dispatch chooses the notices. `approved`, the default, requires
`release/notices` to hold the exact text that the workflow generates for the
current lock file. `draft` packages the generated text for a rehearsal, and the
archives then have `-draft` in their names. Neither choice publishes anything:
the workflow has read access and stores its results as workflow artifacts.

```sh
gh workflow run release-candidate.yml --ref "$branch" -f notices=draft
```

Each lane retains its revision, runtime report, link map, native dependencies,
and installed runner and standalone measurements. It fails when a linked package
or static archive has no entry in the notices. On Linux the map names only the
packages with C, C++ or assembly code; the generator requires a text for every
package in the target graph and every procedural macro. After both lanes pass,
the workflow verifies their archive digests and stores both archives and one
`SHA256SUMS` as a workflow artifact. Windows has its own compatibility lane in the
[runtime qualification workflow](../.github/workflows/runtime-qualification.yml).

## Local rehearsal

Use Python 3.11 or newer and a native Rust 1.100.1 toolchain. From the
checkout root, build the runner and exercise a staged copy. The Linux lane
ships the `dist` profile: whole-program optimization and no symbol table make
the runner a third smaller and quicker to start, and its build takes about
twice as long. The macOS lane stays on `release` until its
[native notice evidence](notice-draft/native-evidence.md) is collected again
for such a build. There, run
`cargo +1.100.1 build --locked --release -p fino --bin fino --features mcp,sqlite`
and use `target/release/fino`.

The Linux runner is built in an [Ubuntu 22.04 image](linux-builder/Dockerfile),
so it needs glibc 2.34 and also starts on Debian 12, Red Hat Enterprise Linux 9
and Amazon Linux 2023. The lane fails when a change makes it need a newer one.
`linux-builder/run.sh` needs Docker on x86-64 Linux and crates that Cargo on the
host has fetched. The tests run on Ubuntu 24.04.

```sh
cargo +1.100.1 fetch --locked --target x86_64-unknown-linux-gnu
release/linux-builder/run.sh cargo build --locked --profile dist -p fino --bin fino --features mcp,sqlite
python3 release/candidate.py --runner target/dist/fino
```

The smoke uses a temporary installation, home and empty PATH directory outside
the checkout. It checks the example, project task, checker diagnostics,
ordinary Luau, a runtime error's traceback, a JSON round trip, interactive
interruption, MCP discovery and invocation, and SQLite.
It builds the bundled example in source and bytecode formats, removes the staged
runner and author source, then launches each relocated app four times. Reports
show the first launch and the next three separately with normal OS caches.

The integration tests start the `release` runner, which Cargo builds with them.
The Linux lane also runs them against the runner it ships. The helper puts that
runner in the place of the `release` one while the tests run:

```sh
cargo +1.100.1 test --locked --release -p fino --features mcp,sqlite --no-run \
  --message-format=json > /path/to/test-artifacts.json
cargo +1.100.1 build --locked -p fino --features mcp,sqlite --examples
export CARGO="$(rustup which --toolchain 1.100.1 cargo)" RUSTUP_TOOLCHAIN=1.100.1
python3 release/runner_tests.py --runner target/dist/fino --artifacts /path/to/test-artifacts.json
```

## Archive inputs

Generate the [third-party notices of each target](notice-draft/README.md) to get the text to approve, with its sources and open questions.

Packaging requires the project license choice and both full texts
([LICENSE](../LICENSE), [LICENSE-MIT](../LICENSE-MIT) and
[LICENSE-APACHE](../LICENSE-APACHE)). It also requires reviewed notices for the
selected feature set at `release/notices/macos-arm64.txt` or
`release/notices/linux-x86_64.txt`. Each input must be a nonempty regular file
matching the checked-in revision. When Cargo.lock or the vendored Luau tree
changes, generate the notices again and approve any difference. [Release checklist](https://github.com/joshrotenberg/fino/issues/137)

```sh
python3 release/candidate.py --runner target/dist/fino --output /path/to/new-candidate-directory
```

The helper checks archive paths, file modes, and contents, then runs the installed
smoke from the extracted directory before writing the archive and its checksum to
the fresh output directory. For a staging test, add
`--fixture-inputs /path/to/disposable-inputs` with the same relative license and
notice paths outside the checkout. The archive then has `-draft` in its name.
