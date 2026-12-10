# Debug the reference line-count module

The line-count reference project runs its task graph, type check, and tests in Fino. To debug its shared `src/lines.luau` module, the fixture launches a separate entry in Lute. That entry reads the same `sample.txt` with `@std/fs` and calls the original `lines.count` function. [Reference project workflow](../README.md#test-a-luau-project) · [Lute debug CLI](https://github.com/luau-lang/lute/blob/v1.0.1-nightly.20261209/docs/cli/debug/index.md)

## Verified on macOS arm64

The verifier checks and tests a temporary copy of the project with Fino, then runs its `report` task. A stdio Debug Adapter Protocol client starts `lute debug serve` and sets a breakpoint in `src/lines.luau` at line 5. Lute initially marks the breakpoint pending, verifies it when the import loads, and stops at the authored line. The top frame's locals contain `breaks = 2`. Continuing emits `sample.txt: 2 lines`, matching the Fino task, and the target exits with status `0`.

A second DAP session launches the original `main.luau`. It stops on an exception at the `@fino/host` import because the target runs under Lute. The shared module is debuggable with the separate entry. Debugging Fino's original entry and its providers needs a debug target running under Fino. Lute's DAP server and its debugger for child Lute runtimes provide a reference for that integration. [Lute debugger architecture](https://github.com/luau-lang/lute/blob/v1.0.1-nightly.20261209/docs/cli/debug/ARCHITECTURE.md)

The pinned Lute 1.0.0 runtime used in the broader compatibility inventory did not expose `lute debug` in the local run. This fixture uses `1.0.1-nightly.20261209`. The local run verified the official `lute-macos-aarch64.zip` against SHA-256 `35289c658e87fb46a3f79db9b11bba51b9e4d98486d165658504b958fd53c814`. The verifier checks the binary's version. [Pinned Lute nightly](https://github.com/luau-lang/lute/releases/tag/v1.0.1-nightly.20261209)

```sh
python3 crates/fino/examples/lute-debugger/verify.py \
  --fino ./target/debug/fino --lute /path/to/nightly/lute
```

[Lute entry and DAP verifier](../crates/fino/examples/lute-debugger) · [Developer tooling epic #11](https://github.com/joshrotenberg/fino/issues/11)
