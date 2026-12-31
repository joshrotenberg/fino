# Execution providers

Issue [#14](https://github.com/joshrotenberg/fino/issues/14) starts with a published Luau tool. An execution provider owns one run from input staging through cleanup. The caller selects a provider explicitly. Local mode runs trusted workloads through the existing Fino process and MCP APIs. Offline mode requires a configured isolation backend and a trusted pack. The provider reports failure when it cannot honor a requested isolation policy.

## Request and authority

| Field | Contract |
| --- | --- |
| Program | The host selects a runner or pack and records its identity. A published tool supplies a `.finomcp` artifact and its full SHA-256. The runner validates the artifact manifest and bundled source before serving it. MCP input and output schemas travel in the existing artifact. |
| Arguments | Programs receive a literal argument vector. A tool call sends its JSON arguments through MCP, keeping them separate from runner arguments. |
| Inputs | The caller supplies a workspace capability and an explicit list of workspace-relative regular files with their destination names. The host opens them relative to the granted directory, rejects traversal and symlinks, and snapshots their bytes into a fresh staging directory before launch. Published `read_file` tools receive the staged input directory and read by basename. |
| Outputs | Declare the permitted artifact paths and byte budgets before execution. Return those files after the run settles, with their byte sizes and digests. Treat missing, oversized, or unsafe requested paths as errors and stage copy-back before publishing it. Other guest writes stay in the guest. |
| Limits | The host bounds input count and bytes, execution time, each output stream, artifact bytes, and concurrency. An already active host deadline can shorten the requested run. |
| Environment | Offline execution uses a fresh guest with networking disabled, no exposed ports, and no host mounts or forwarded credentials. Guest environment comes from the selected pack and explicit host settings. |

## Events and cleanup

A run has one owner and one terminal outcome. Stream stdout and stderr separately in the order the provider observes chunks, tagged with the run ID. Keep a typed tool result separate from process output and exit status. Crossing an output limit requests cancellation and reports the limit with the retained partial output. Process exits, MCP tool errors, transport failures, timeouts, cancellations, and cleanup failures are distinguishable.

An execution deadline covers staging, startup, and work. On timeout, cancellation, or disconnect, the provider stops work and continues cleanup within a separate bounded budget. Keep the concurrency slot until the child has been reaped or the machine and its storage are gone. If cleanup cannot be confirmed, report that fact with the run identity and preserve the information required for recovery. Publish a terminal event only after settlement. A repeated invocation gets a fresh staging directory and, for the offline provider, a new guest from the same pack.

## Published tool replay

The qualification fixture publishes `file_summary` from separate copies of the same inputs and checks byte-for-byte agreement. It removes the copied source trees, runs the typed MCP client, and verifies a declared input, an undeclared filename, and a traversal attempt to an existing synthetic file outside the grant. The local run gives the tool only the staged input directory through its filesystem grant.

The optional Smol replay starts a fresh machine from a digest-pinned local pack, checks engine configuration before and after startup, and checks the default routes after startup. It copies the same artifact, input, and client into the guest along with an explicitly selected Linux Fino build. It verifies the runner and artifact digests inside the guest, compares discovery and results with the local run, deletes the machine, and checks that the base pack, engine inventory, and machine storage are in the expected state. This fixture qualifies the backend independently of the native offline launcher. Use a stable, trusted pack file during the fixture run. [Luau client](../crates/fino/examples/runtime-isolation/replay.luau) · [Replay verifier](../crates/fino/examples/runtime-isolation/verify.py)

The verifier uses Python 3.11 or later.

<!-- sample: checkout -->

```sh
cargo build --locked --features mcp
python3 -B crates/fino/examples/runtime-isolation/verify.py --runner target/debug/fino
```

For the offline replay, build Fino with `mcp` for the pack's Linux architecture. Give the verifier that runner, the pinned engine, a trusted local pack, and its known SHA-256:

<!-- sample: skip="it needs the Smol engine and a local pack" -->

```sh
python3 -B crates/fino/examples/runtime-isolation/verify.py \
  --runner target/debug/fino --guest-runner "$linux_fino" \
  --engine "$smolvm" --pack "$pack" --pack-sha256 "$pack_sha256"
```

The prepared playground pack used for the initial comparison is documented in the [MCP evaluation](mcp-consumers.md#run-through-an-offline-provider). The replay uses the runner passed with `--guest-runner` for testing current Fino and can reuse the pack without modifying it. [Smol pack format](https://smolmachines.com/docs/introduction/concepts/packs-and-smolmachine)

### Initial qualification

Three consecutive replays on macOS arm64 with SmolVM 1.37.5 and an arm64 Linux musl guest runner built from `b7ba49f` returned the same schemas and counts. Both backends rejected the omitted input and traversal. Each offline run used a fresh guest. The prepared pack's SHA-256 remained `294f763ef1e5d9e5da0ea16ab6ecbe8148be0ec89c9ab8340eaabdebb876c7a8`. The verifier rejected a mismatched digest before guest creation.

Local replay took 59–60 ms. Offline replay took 1.47–1.58 seconds including guest creation, staging, execution, and verified deletion. The prepared pack was already available on disk. These measurements exclude artifact publication, runner builds, and pack preparation.

### Lifecycle qualification

Add `--lifecycle` to the offline replay command to exercise a guest command exiting with status 23, a two-second host deadline after command start, SIGINT, and independent stdout and stderr limits of 4 KiB. Every command emits a start marker from inside the guest. The SIGINT case delivers the signal to the host verifier after observing the marker, using the same Python interrupt handler as Ctrl-C. The limit cases retain exactly 4 KiB of the affected stream. The JSON report gives the exit status or stop reason and the retained byte count for each stream.

The verifier reaps the local Smol client process and confirms deletion of the guest and its storage before it starts another guest. After each fault, a fresh guest discovers and calls `file_summary` and matches the local result. This exercises command deadlines after boot and the fault paths of the qualification harness on macOS arm64 with the same pinned pack. [Fault cases](../crates/fino/examples/runtime-isolation/lifecycle.py)

## Serve a published artifact offline

`fino --mcp mcp serve-offline` is an opt-in stdio server command for normal MCP clients. It starts one offline guest per server session and runs Fino's existing artifact server in it. The client receives discovery and `tools/call` results on stdout, including the existing `structuredContent` field. Tool diagnostics go to stderr.

Build both Fino binaries with `mcp` enabled. Use the host binary on the machine running the MCP client and the Linux binary matching the pack's architecture in the guest. The launcher is qualified on macOS arm64 with an arm64 Linux musl guest, SmolVM 1.37.5, and the prepared local pack identified above.

On arm64 Alpine Linux, use the native Rust toolchain and GCC/G++ to build the release guest runner from the checkout root.

<!-- sample: skip="it needs an arm64 Alpine system with a native toolchain" -->

```sh
cargo build --locked --release -p fino --bin fino --target aarch64-unknown-linux-musl --features mcp
```

Copy `target/aarch64-unknown-linux-musl/release/fino` from Linux to the checkout root on the MCP host as `fino-linux-arm64`. From that directory, pass the copy to `--guest-runner`.

<!-- sample: skip="it needs the Smol engine and a local pack" -->

```sh
linux_fino="$PWD/fino-linux-arm64"
fino --mcp mcp publish --fs-read crates/fino/examples/mcp-file-summary/tool.luau -o summary.finomcp
fino --mcp mcp serve-offline --engine "$smolvm" \
  --pack "$pack" --pack-sha256 "$pack_sha256" --guest-runner "$linux_fino" \
  --artifact summary.finomcp --root "$fixtures" --input notes.txt
```

Configure the second command as the client's stdio executable and arguments. A tool declaring `read_file` takes a root and at least one explicit `--input`. Repeat the flag for up to 16 regular files of at most 1 MiB each. Names are UTF-8 basenames without colons. The launcher snapshots only those files and rejects symlinks. An artifact without the capability serves without input flags.

The launcher verifies a private pack snapshot against the supplied SHA-256 and checks the copied runner and artifact digests in the guest. Setup uses a 20-second budget. The stdio session stays open until the client closes it, and each tool call has the same five-second Luau deadline as local serving. SmolVM 1.37.5 forwards guest stdout as raw protocol data in interactive mode without a TTY. SIGINT ends the session with status 130 and SIGTERM with 143, after teardown, and drops any in-flight reply. Both EOF and interruption trigger verified guest deletion. If cleanup cannot be confirmed, the launcher reports the private workspace path for recovery. The harness's individual stream caps and artifact copy-back contract remain separate work.

Add `--stdio-bridge` to the optional Python replay command above to qualify the native launcher. It compares the whole MCP discovery and result with local serving, adds an omitted file under the host input root, and verifies workspace deletion after EOF and after sending SIGINT to an initialized server. [Replay verifier](../crates/fino/examples/runtime-isolation/verify.py)

On the qualified system, two native client sessions took 3.93–3.95 seconds from client launch through discovery, three tool calls, and deletion. The pack was already on disk. A separate client remained idle for 66 seconds after initialization, then discovered and called `file_summary` successfully and completed cleanup on EOF.

### Pack preparation and launch timing

`measure.py` builds a new Smol pack from a pinned linux/arm64 Alpine OCI manifest using empty engine state and staging directories. That measurement covers the pack command and any registry work it performs. Install the engine and build both Fino binaries before running it. [Smol pack CLI](https://smolmachines.com/docs/local/pack-and-smolmachine-cli) · [Alpine official image](https://hub.docker.com/_/alpine)

<!-- sample: skip="it measures the Smol engine and downloads an image" -->

```sh
python3 -B crates/fino/examples/runtime-isolation/measure.py \
  --runner "$host_fino" --guest-runner "$linux_fino" --engine "$smolvm"
```

The first session starts from the newly prepared pack before any other launch uses it. Five sessions then repeat the same workload serially. Each session starts a fresh offline guest, discovers the tool, makes three calls, and waits for verified teardown. Every result must match the local baseline. The verifier observes the native launcher workspace during each session and requires its removal before recording the sample. The verifier requires Alpine 3.22.8 after timing, confirms the pack digest stayed the same, and prints the raw times and runner, pack, and artifact digests as JSON.

These are first-use and repeat measurements for one prepared pack. The host retains its normal filesystem caches throughout. Host setup, tool publication, Fino compilation, and the local baseline are outside the recorded timings. [Measurement script](../crates/fino/examples/runtime-isolation/measure.py)

On an Apple M4 Pro running macOS 27.2.1, with SmolVM 1.37.5 and both dev-profile Fino binaries built from `cb6b5fc`, each run prepared its own 20.8 MB Alpine 3.22.8 pack. All 12 sessions matched the local result and removed their guest workspaces.

| Python | Pack preparation | First session | Median of five repeats | Repeat range |
| --- | ---: | ---: | ---: | ---: |
| Normal | 3.372 s | 3.486 s | 3.528 s | 3.488–3.680 s |
| `-O` | 3.192 s | 3.526 s | 3.538 s | 3.500–3.556 s |

Both runs produced the same `.finomcp` artifact SHA-256, `86476eb56f227d3f6152ecad1ca6afa2c1ea3e213d8d9d1f1d65763a195ae635`. The two generated packs had different digests. Each pack kept its measured identity throughout its sessions.
