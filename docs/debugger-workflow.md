# Debug the reference line-count module

`fino debug --stdio` lets an editor stop a script at a breakpoint and show its local values. This page sets it up with the line-count example.

## Debug the project with Fino

Use the installed `fino` on Unix to run, check, test, watch, and debug the line-count reference project. Set your Debug Adapter Protocol client's executable and arguments to the following command. The command uses stdin and stdout for DAP frames. [Reference project workflow](guide/testing.md#options-reports-and-exit-status) · [Debug Adapter Protocol](https://microsoft.github.io/debug-adapter-protocol/overview)

<!-- sample: skip="a debug client drives this command over pipes, and the debug_stdio test does that" -->

```sh
fino debug --stdio
```

Run `fino debug --help` or `fino debug -h` to print the adapter invocation. If your project has a runnable local entry named `debug`, use `fino ./debug --help` to pass the flag to that entry.

Set these fields on the client's `launch` request, using the absolute path to your reference project for `cwd`. Set a line breakpoint at `src/lines.luau:5` before the client sends `configurationDone`.

```json
{
  "program": "main.luau",
  "cwd": "/path/to/reference-project",
  "args": ["sample.txt"]
}
```

The breakpoint starts pending and is verified during `require("./src/lines")`. At the stop, the top frame is `src/lines.luau:5` and the Locals scope shows `breaks = 2`. Continue to get `sample.txt: 2 lines` and exit status `0`. The automated test uses the original project source and a copy of the Fino binary outside the checkout. It also verifies repeated hits and interruption on input pipe closure.

A verified line breakpoint has been installed at the line Luau returned. The adapter can pause when the entry coroutine reaches that line in a yieldable call. If execution hits it in another coroutine or in a call that cannot yield, the VM records the first skipped hit at that line in each compiled function. The adapter sends its actual location and reason to the debug console at the next stop or exit. After 128 distinct skipped sites in one launch, a single console message explains that further notices are suppressed. Breakpoints stay installed. For example, one function can run as a `table.sort` comparator and later stop at the same line when called directly or through `pcall`.

A script without the [`-- fino: script` marker](guide/scripts.md#mark-a-file-as-a-script) runs before the debugged entry coroutine starts. A breakpoint in it is skipped with the reason `execution is outside the debugged entry coroutine`. Add the marker to stop in the script or in the functions it calls. A `main` function needs no marker.

The adapter supports one source launch, line breakpoints configured before execution, a top frame with read-only scalar locals for the entry coroutine, continue, and disconnect. Compound values show their type. During execution, the client can list the entry thread or disconnect to request interruption. The adapter runs the debug VM in interpreter mode. The debuggee gets EOF on stdin. Fino's Luau print and I/O functions emit DAP output events, and native or inherited process output goes to the adapter's stderr.

<!-- sample: checkout -->

```sh
cargo test --locked -p fino --test debug_stdio
```

## Compare with Lute

The Lute fixture launches a separate entry that reads the same `sample.txt` with `@std/fs` and calls the original `lines.count` function. [Lute debug CLI](https://github.com/luau-lang/lute/blob/v1.0.1-nightly.20261209/docs/cli/debug/index.md)

## Verified on macOS arm64

The verifier checks and tests a temporary copy of the project with Fino, then runs its `report` task. A stdio Debug Adapter Protocol client starts `lute debug serve` and sets a breakpoint in `src/lines.luau` at line 5. Lute initially marks the breakpoint pending, verifies it when the import loads, and stops at the authored line. The top frame's locals contain `breaks = 2`. Continuing emits `sample.txt: 2 lines`, matching the Fino task, and the target exits with status `0`.

A second DAP session launches the original `main.luau`. It stops on an exception at the `@fino/host` import because the target runs under Lute. The shared module is debuggable with the separate entry. Lute's DAP server and its debugger for child Lute runtimes provide a reference for a Fino-native adapter. [Lute debugger architecture](https://github.com/luau-lang/lute/blob/v1.0.1-nightly.20261209/docs/cli/debug/ARCHITECTURE.md)

The pinned Lute 1.0.0 runtime used in the broader compatibility inventory did not expose `lute debug` in the local run. This fixture uses `1.0.1-nightly.20261209`. The local run verified the official `lute-macos-aarch64.zip` against SHA-256 `35289c658e87fb46a3f79db9b11bba51b9e4d98486d165658504b958fd53c814`. The verifier checks the binary's version. [Pinned Lute nightly](https://github.com/luau-lang/lute/releases/tag/v1.0.1-nightly.20261209)

<!-- sample: skip="it needs a Lute nightly build and Python" -->

```sh
python3 crates/fino/examples/lute-debugger/verify.py \
  --fino ./target/debug/fino --lute /path/to/nightly/lute
```

[Lute entry and DAP verifier](../crates/fino/examples/lute-debugger) · [Developer tooling epic #11](https://github.com/joshrotenberg/fino/issues/11)

## Break inside Fino's own VM

On macOS arm64, the Rust example runs the original `main.luau` with Fino's loader, disk filesystem, and stdout provider. It registers a pending breakpoint at `src/lines.luau:5`. When the entry reaches `require("./src/lines")`, Fino compiles the module and calls the file chunk hook. The hook sets the breakpoint before the initializer runs, and the entry stops when it later calls `lines.count`.

<!-- sample: checkout -->

```sh
cargo run --locked -p fino --example debug_breakpoint
```

Luau returns `LUA_BREAK` before the entry writes its report. The example verifies the source path and reads the hook's snapshot of line 5 and `breaks = 2`. Removing the breakpoint and continuing prints `sample.txt: 2 lines`. A second run in the same VM prints the same report. The example keeps the breakpoint and diagnostics on stderr and the program output on stdout.

Use the line and locals captured inside the breakpoint hook. After the hook returns, Luau has backed up the program counter so the breakpoint instruction can run again on resume. In this fixture, a later frame lookup reported line 4 even though the hook stopped at line 5. The example uses Luau's raw resume to handle `LUA_BREAK` separately from normal completion. It uses debug level 2 and disables native codegen in that VM. [Luau breakpoint and frame API](https://github.com/luau-lang/luau/blob/0.748/VM/include/lua.h) · [Luau hook implementation](https://github.com/luau-lang/luau/blob/0.748/VM/src/lvmexecute.cpp)

The caller-owned VM registers the hook with `fino::set_file_chunk_hook`. The callback receives the canonical path and compiled function for filesystem-backed entries and uncached imports. Rejecting a chunk leaves it eligible for a later retry. The installed runner uses this hook in its DAP session. [Rust breakpoint example](../crates/fino/examples/debug_breakpoint.rs)
