# Runtime qualification

The manually dispatched [Luau runtime qualification workflow](../.github/workflows/runtime-qualification.yml) runs the same optimized release build and probe on macOS arm64, Linux x86-64 and Windows x86-64. It stores a JSON report per runner. The workflow pins the Rust toolchain and requires native codegen support. The probe makes no timing assertions.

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
