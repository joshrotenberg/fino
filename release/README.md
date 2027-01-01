# Release Fino

Two tools make a release. [release-plz](https://release-plz.dev) decides the version and makes the tag. [cargo-dist](https://axodotdev.github.io/cargo-dist/) makes the GitHub release.

1. Every push to `main` runs [release-plz.yml](../.github/workflows/release-plz.yml). It opens or updates one draft pull request with the label `release`. That sets the next version and puts a heading for it above the entries under `Unreleased` in the changelog. Write the entries by hand, in the pull request of each change. A change only in `vendor`, `docs`, `release` or `.github` opens no release on its own. It goes out with the next one.
2. Mark that pull request ready. This starts [release-build.yml](../.github/workflows/release-build.yml) on it, which builds, tests and packs the two crates and both archives in about 30 minutes. Squash and merge when it passes: a version on crates.io cannot be replaced. If `main` moves first, release-plz updates the pull request, and the build starts again, or it opens a new draft in its place. Wait for the new build. The `release` job stops before it publishes when the merged files differ from the ones that were built.
3. Merging the pull request is the release. release-plz recognizes it by its branch, whose name starts with `release-plz-`. Do not use that prefix for other work. release-plz publishes `fino-convert` and `fino` to crates.io, creates the tag `v<version>` and makes a draft GitHub release with the text from [release-plz.toml](../release-plz.toml).
4. The tag starts [release.yml](../.github/workflows/release.yml), which cargo-dist generates from [dist-workspace.toml](../dist-workspace.toml). It runs `release-build.yml` again on the tagged commit, makes the install script and `sha256.sum`, uploads them with the archives to the draft and publishes it.

| Problem | What to do |
| --- | --- |
| The `release` job stopped because the merged source was not built | Nothing is published. Push a branch at the merge commit, run `gh workflow run release-build.yml --ref <branch>`, and run the job again when that passes. |
| The release pull request is merged, and the `release` job passed without publishing | GitHub had not linked the commit to the pull request yet. Run the job again. |
| The `release` job failed before `fino` was on crates.io | Run it again. It skips `fino-convert` if that is already published. |
| The `release` job failed after `fino` was on crates.io, and the tag is missing | Running it again does not help. Once no `release` job is running, create the tag on the merge commit with your own account: `git tag v<version> <commit>` and `git push origin v<version>`. Then create the draft as in the next row. |
| The draft is missing | `gh release create v<version> --draft --verify-tag --title "Fino <version>" --notes "<text>"`, with the text from `release-plz.toml` |
| A job of `release.yml` failed | The GitHub release stays a draft. Run the failed jobs again. If the upload stopped part-way, delete the files of the draft first. |
| The commit is at fault, and `fino` is not on crates.io | Make the fix on a branch whose name starts with `release-plz-`, such as `release-plz-fix`, and wait for `release-build.yml` on its pull request. The merge releases the same version. If the fix changes `fino-convert` and that is already published, also raise the version of `fino-convert`. release-plz opens no new pull request for a version that is on `main` and not published. |
| The commit is at fault, and `fino` is on crates.io | Fix it on `main` and release the next version. |

Do not edit `release.yml`. Change `dist-workspace.toml` and run `dist generate` with the version of cargo-dist that the file names. Every pull request runs `dist plan`, which fails when the two differ.

The crate `fino` contains files from outside `crates/fino`: the Luau analyzer, the module reference and the license texts. The links in `crates/fino/package` and beside its `Cargo.toml` put them there, so pack it on macOS or Linux.

## Secrets

| Name | Use |
| --- | --- |
| `COMMITTER_TOKEN` | A personal access token for this repository with read and write access to contents and pull requests. release-plz uses it for the pull request, the tag and the draft, because GitHub starts no workflow for what `GITHUB_TOKEN` creates. |
| `CARGO_REGISTRY_TOKEN` | A crates.io token that can publish new crates and new versions. |

## Rehearsal

Started by hand, `release-build.yml` does the same build and publishes nothing. Its results are workflow artifacts:

```sh
gh workflow run release-build.yml --ref "$branch"
```

It checks the dispatched commit on macOS 15 arm64 and Ubuntu 24.04 x86_64. Both lanes
run the package tests without the default features and the selected release-feature tests. macOS
also verifies the pinned Lune and Lute archives and runs the compatibility
comparison. [Compatibility pins](../docs/runtime-compatibility.md#release-pins)
After both lanes, it makes the install script and installs from the new archives on both systems.
A separate job packs the two crates and builds them from the packed copies.

`release/notices` must hold the exact text that the workflow generates for the
current lock file, apart from Fino's own version number. A release stops when it does not. To
rehearse before new notices are approved, add `-f notices=draft`. This packages
the generated text, and the archives then have `-draft` in their names. Such a run makes no install script.

Each lane retains its revision, runtime report, link map, native dependencies,
and installed runner and standalone measurements. It fails when a linked package
or static archive has no entry in the notices. On Linux the map names only the
packages with C, C++ or assembly code; the generator requires a text for every
package in the target graph and every procedural macro. Windows has its own compatibility lane in the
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
