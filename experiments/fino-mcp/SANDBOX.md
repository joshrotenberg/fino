# Optional local sandbox for code-mode runs

An MCP client can search a workspace for “whitespace delimited document”, read the returned module path and signature, and call word-count with just the input document selected for transfer. The host stages the program's literal imports. Each call gets a fresh VM with its network blocked. The host persists only the artifacts requested through `save` and retains the source and invocation sample of successful runs for the life of the session.

```json
{
  "language": "luau",
  "source": "local ctx = ...; local wc = require('./word-count.tool.luau'); return wc.count(ctx, {directory = '.', file = 'notes.txt'})",
  "files": ["notes.txt"]
}
```

Both the Fino and Luau callers returned the number `4`, stdout `4\n`, empty stderr, and exit status `0` for the four-word fixture. Changing the document to two words returned `2` on the next run. For a small Luau word-count including its nested stdio tool call, one Apple Silicon development machine measured 23 ms median on the host and 348 ms in a fresh VM. These are five consecutive end-to-end MCP calls per backend with a running server and a locally cached pack. The first measured calls were 31 ms and 425 ms respectively. Image acquisition and server startup were outside the measurement.

## What crosses the boundary

- Literal relative `require` paths in source and its dependencies follow the core resolver's filename and directory-init rules. Fino modules, Luau, and compatible `.lua` files can import one another. Staging preserves workspace-relative names and shares a single snapshot for repeated imports.
- A packed alias such as `@playground/file-summary` resolves to the code baked into the image. Dynamic paths, including ones synthesized by macros, require explicit selection of files the literal graph cannot reach. The host scans written `require-macros` declarations and their literal imports conservatively. Transformers execute in the guest.
- Data files come from the configured workspace and must be explicitly listed. Host path traversal, symlinks, and directories are rejected. Stage construction opens regular files relative to the workspace directory descriptor. Data and dependencies share a 16 MiB and 256-file budget. Each analyzed source file and the inline entry are limited to 1 MiB.
- One server admits two VMs concurrently, including packed publication checks. Busy callers can retry. Worker execution is limited to 30 seconds and each captured stream to 1 MiB. Machine startup, staging, and deletion add to the elapsed time. A checked pack includes the Linux analyzer. A runtime-only pack can run scripts and save a shebang script, and rejects typed publication.
- `search` reads local catalog metadata. Plain `save` writes a script into the workspace. `save.publish` checks the exported function against its declared signature in a separate fresh offline guest before publishing. Source and imports are staged again from the workspace at publication time. Inputs, guest filesystem writes, and processes have no automatic copy-back path.

## Reproduce

Use the [guest build and engine instructions](README.md#run-the-published-tool-in-a-local-smol-vm). Build the host with `cargo build --locked --features smol`. A Linux arm64 guest linked against musl and compiled with `FINO_PLAYGROUND_RESOURCE_ROOT=/opt/fino` runs the same CLI and guest worker. Set `SMOLVM` to the matching 1.38.1 local engine. The engine requires local virtualization for this platform.

For typed publication the spike uses the Luau 0.749 analyzer at commit `5d0e79e61d11ac01888802afabf2476d4e18a0f4`. With the arm64 musl GCC tools on PATH, prepare a static Linux analyzer and bake a pack with it. The image builder expects an unused output filename.

```sh
git clone --depth 1 --branch 0.749 https://github.com/luau-lang/luau.git target/luau-0.749
cmake -S target/luau-0.749 -B target/analyzer -DCMAKE_SYSTEM_NAME=Linux \
  -DCMAKE_SYSTEM_PROCESSOR=aarch64 -DCMAKE_C_COMPILER=aarch64-unknown-linux-musl-gcc \
  -DCMAKE_CXX_COMPILER=aarch64-unknown-linux-musl-g++ -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_CXX_FLAGS_RELEASE="-O1 -DNDEBUG" -DCMAKE_EXE_LINKER_FLAGS="-static -s" -DLUAU_BUILD_TESTS=OFF
cmake --build target/analyzer --target Luau.Analyze.CLI -j 8
python3 -B build_smol_image.py --engine "$SMOLVM"
python3 -B build_smol_image.py --engine "$SMOLVM" --analyzer target/analyzer/luau-analyze \
  --output target/smol-images/fino-checked.smolmachine
python3 -B verify_code_smol.py --engine "$SMOLVM"
python3 -B verify_staging.py --engine "$SMOLVM" --runtime-pack target/smol-images/fino-runtime.smolmachine
python3 -B verify_sandbox_lifecycle.py --engine "$SMOLVM"
```

The [stdio parity test](verify_code_smol.py) observes the engine's network setting during each run, compares both languages to host execution, and tests missing input, separate output streams, exit statuses and saved source. The [staging test](verify_staging.py) makes the host analyzer unavailable, publishes through MCP, checks a wider return type is rejected, searches from a fresh server, and exercises a directory-init Luau module → Fino adapter → published Luau tool → baked alias. It also covers macro imports, computed imports, ambiguous and missing modules, path confinement and size budgets. The [lifecycle test](verify_sandbox_lifecycle.py) exercises concurrent calls, timeout followed by another run, and disconnection. The [image test](verify_smol_image.py) checks a clean guest, the guest's default route, pack immutability and VM disk cleanup.

## Branch handoff

Keep the implementation in `experiments/fino-mcp` on `spike/smol-code-sandbox`. It builds independently of the main binary and carries the playground's core alias, inline-source and resolver changes against Fino `287bed9`. Binaries, VM disks, and downloaded toolchains are local build products. To publish the prepared branch from its checkout when ready, run `git push -u origin spike/smol-code-sandbox`.

For the runtime-first project, the smallest port is a packed backend for the existing plain Luau runner behind an optional Cargo feature and an explicit pack flag. Port the shared literal-import API and the data-only word-count test with it. Follow with typed publication if the runtime exposes it. Compare against current main's runner and namespace registration before bringing over any older core patches.

This spike qualifies a local workflow with an operator-selected pack and a dedicated workspace. Before distributing it, version and verify the guest runner/alias manifest and pack digest, exercise installation on each supported architecture, and add recovery for abrupt host death or a stalled engine operation. The host parses source and retains session receipts. A public multi-user service would also need authorization for workspace reads, quotas across servers and sessions, and a separate review of the host-side parser and resource limits.
