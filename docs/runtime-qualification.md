# Runtime qualification

The manually dispatched [Luau runtime qualification workflow](../.github/workflows/runtime-qualification.yml) runs the same optimized release build and probe on macOS arm64, Linux x86-64 and Windows x86-64. It stores a JSON report per runner. The workflow pins the Rust toolchain and requires native codegen support. The probe makes no timing assertions.

The manual release candidate workflow runs the two native release lanes, including the installed runner and archive checks. [Candidate inputs and local rehearsal](../release/README.md)

```sh
FINO_QUALIFICATION_REPORT="$PWD/qualification.json" \
  cargo test --locked --release -p fino --test runtime_qualification --test namespaces -- --nocapture
```

- **Startup.** Time a fresh CLI process evaluating a one-line Luau program. Record the first launch and the median of 15 subsequent processes on that runner. The first measurement does not clear OS caches.
- **Native execution.** Time nine calls with codegen disabled and nine with it enabled. A Luau VM frame probe verifies execution mode immediately before and after a typed numerical loop of one million iterations. Both modes must produce the same result.
- **Cancellation.** Interrupt a numeric loop from another thread in both interpreter and native execution. Measure request-to-return time and verify that the next evaluation succeeds. The Unix CI jobs also exercise live subprocess output, child reaping and Ctrl-C. Fino's Windows process provider currently reports that child execution requires Unix.
- **Diagnostics.** With an empty PATH, compare the CLI error, exit code and authored line/column with the embedded checker. The namespace test covers a second authored diagnostic for the Lune filesystem adapter.

Each report describes one run on one machine. [Probe source](../crates/fino/tests/runtime_qualification.rs) · [GitHub-hosted runner architectures](https://docs.github.com/en/actions/how-tos/write-workflows/choose-where-workflows-run/choose-the-runner-for-a-job)

## Qualification status

| Platform | Startup first / warm median | Numeric loop interpreter / native | VM interrupt interpreter / native | Authored diagnostics |
| --- | ---: | ---: | ---: | --- |
| macOS arm64, local release build | 5.58 / 5.91 ms | 5.05 / 1.24 ms | 0.131 / 0.050 ms | CLI and embedded checker matched at line 2, column 19 |
| Linux x86-64 | Pending native run | Pending | Pending | Pending |
| Windows x86-64 | Pending native run | Pending | Pending | Pending |

The local run used macOS 27.2.1 and Rust 1.100.1. It also passed the namespace and Unix process suites. GitHub Actions rejected all three hosted jobs before execution. The workflow is ready to dispatch when hosted CI becomes available. [Measured revision](https://github.com/joshrotenberg/fino/commit/7169183325d102cddca9bf53eb4d326679288bc0) · [Hosted run](https://github.com/joshrotenberg/fino/actions/runs/48199227770)

The qualification and namespace tests also passed `cargo check` from macOS for `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-gnu` using Zig as the C++ cross-compiler. The host archiver warned about foreign object formats. Native linking, execution and timings remain pending on both platforms.

## Optional Lua conversion

The [release qualification recipe](../crates/fino/examples/lua-conversion-rocks/README.md#release-qualification) builds an optimized runner for each Cargo configuration. It exercises the stock Lua conformance suite, both pinned package graphs, relocated source and bytecode executables, and the Rust graph bundle with a conversion-disabled consumer. [Tracking epic #32](https://github.com/joshrotenberg/fino/issues/32)

| Platform | Qualification | Preconverted launch median | On-load launch median | Paired launch delta |
| --- | --- | ---: | ---: | ---: |
| macOS arm64 | 17 conformance cases, both package fixtures and the graph round trip passed | 20.39 ms | 24.73 ms | +4.39 ms |
| Linux x86-64 | Pending native run | — | — | — |
| Windows x86-64 | Pending native run | — | — | — |

The macOS run used an Apple M4 Pro, macOS 27.2.1 (26B131), and Rust 1.100.1. The runner was built from [`ba80b6c`](https://github.com/joshrotenberg/fino/commit/ba80b6cbe4d5f8017e0d1577fc868c5b40a1dbf0) and measured with the [qualification scripts at `ded9bb2`](https://github.com/joshrotenberg/fino/commit/ded9bb2037c1df236c26c08a2e210b96b7f7b994). Those scripts move both package executables before running them. The same release binary ran both launch paths in 80 pairs with warm file caches. The paired p10–p90 range was 3.93–5.03 ms. The post-load paired median was +0.041 µs per call. The initial release baseline measured +6.51 ms for the same launch comparison. [Current report](../crates/fino/examples/lua-conversion-rocks/release-macos-arm64-ba80b6c.json) · [Initial report](../crates/fino/examples/lua-conversion-rocks/release-baseline.json)

## Installed runner and relocated apps

The following rehearsal runs on Apple Silicon. From the checkout root, build one locked release runner in a fresh Cargo target. The staged runner checks and runs the strict line-total example, including its local imports, then builds source and bytecode apps. Each recipient directory gets a single executable.

```sh
sh scripts/rehearse-standalones-macos.sh
```

The rehearsal verifies that each invocation of line-total prints exactly `coffee 18.00` followed by a newline, writes nothing to stderr and exits 0. The policy denies reads of the build checkout, primary worktree and Cargo target. It limits execution to the named Fino binary for each invocation. The runner and the project files are removed before the recipient launches. The final line gives the temporary directory for inspection and cleanup.

### Measured local run

[Revision `8caf653`](https://github.com/joshrotenberg/fino/commit/8caf653407b876909c387ff815a8f88415e6a8be) ran on macOS 27.2.1 (26B131), arm64, with Rust/Cargo 1.100.1 and without the `mcp` and `sqlite` features, which were off by default at that revision. The staged runner reported `fino 0.1.0` and measured 17,969,232 bytes. The checker, file CLI and both standalone builds worked with an empty directory on PATH. Access probes confirmed that the worktree, primary checkout and Cargo target were unreadable and clang could not execute.

| Relocated line-total | Bytes | First launch | Median of next 15 launches |
| --- | ---: | ---: | ---: |
| Source | 18,035,266 | 203.78 ms | 12.57 ms |
| Bytecode | 18,035,266 | 201.37 ms | 12.41 ms |

A Python driver already running inside the restricted environment timed process creation through exit and captured stdout and stderr. Each sample launched a fresh process with `coffee` from the directory containing only that app. The first launch was the newly built file's first execution on the build host. Download quarantine and Gatekeeper behavior on another Mac remain untested. OS caches were left in their normal state.

A second strict script round-tripped the arguments `--help`, an empty string, `two words` and `café`. Its requested error exited 1 and identified the authored Luau line in both apps. Sending SIGINT after the script printed a ready marker in a busy-loop test yielded `evaluation interrupted` and exit 130 from the CLI and both apps. The checked [task-scope example](../crates/fino/examples/task-scope.luau) also ran in all three forms. It cancelled a suspended task and timers and completed a second scope in the same VM with identical output.

### Local packaging inventory

- The binary alone ran these examples. Its Mach-O load commands referenced macOS system libraries and frameworks. Scripts that invoke external tools need those programs on the recipient host.
- The default runner embeds the [Luau 0.748 analyzer and linked VM](../vendor/luau-analysis/README.md). The checkout contains [Luau](../vendor/luau-analysis/LICENSE.txt) and [Lua](../vendor/luau-analysis/lua_LICENSE.txt) notices.
- The workspace has no top-level project license file at the measured revision. The staged handoff contains no notice bundle. A project license decision and a reviewed notice inventory for the selected features and target remain open. Reconcile the locked graph with native components and embedded data. Inputs include the `luau0-src` crate notice, the `libsui` executable writer, AWS-LC and the webpki root certificates.
- This run covers literal relative imports and built-in namespaces. [Package and standalone work](https://github.com/joshrotenberg/fino/issues/12) tracks declared dependencies, non-code assets, locked restore and external executable requirements. [Agent tooling](https://github.com/joshrotenberg/fino/issues/20) owns its dependency-map consumer. Linux x86-64 and Windows x86-64 still need native installation and relocation evidence.
