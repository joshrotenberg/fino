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

Each report describes a qualification run on one hosted runner. [Probe source](../crates/fino/tests/runtime_qualification.rs) · [GitHub-hosted runner architectures](https://docs.github.com/en/actions/how-tos/write-workflows/choose-where-workflows-run/choose-the-runner-for-a-job)
