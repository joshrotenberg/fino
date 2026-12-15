# NetRay compiler migration fixture

This opt-in fixture runs AstaWasTaken/NetRay-Compile at revision
`bf31a779fe8d24743d611206d092f97a3c0e950d` against its checked-in
`Benchmark/RemoteScope.idl`. NetRay-Compile is MIT licensed, copyright © 2026
Asta. The verifier stages its original `LICENSE` alongside the unchanged
compiler and CLI. [Pinned source and license](https://github.com/AstaWasTaken/NetRay-Compile/tree/bf31a779fe8d24743d611206d092f97a3c0e950d)

Provision the [pinned codeload tar.gz archive](https://codeload.github.com/AstaWasTaken/NetRay-Compile/tar.gz/bf31a779fe8d24743d611206d092f97a3c0e950d)
locally. Its SHA-256 is
`024883e3c32005b66905c5995b6f8f0d54d85d87522fea5461cf4ae29f2966e1`.
Use a local Fino build, Python 3.9 or later, and a local Lune 0.11.2 executable.
The macOS arm64 Lune executable used for the fixture has SHA-256
`485312f387d9be09683b1f40aa98b11e04aa6a1f23e45784ec56a2480ecdf17d`.
The verifier checks Lune's reported version. [Lune release](https://github.com/lune-org/lune/releases/tag/v0.11.2)

Run from the Fino checkout root with locally provisioned build dependencies.

```sh
cargo build --locked -p fino
mkdir -p target
python3 crates/fino/examples/runtime-compat/netray/verify.py \
  --archive /path/to/netray.tar.gz --lune /path/to/lune \
  --fino ./target/debug/fino --scratch-parent ./target
```

The verifier checks the archive hash before staging its `src/**/*.luau`,
`cli/netray.luau`, `Benchmark/RemoteScope.idl`, and `LICENSE` in a temporary
directory. It forms the reference with the original CLI from the staged project.

```sh
lune run cli/netray.luau compile Benchmark/RemoteScope.idl --out-dir <scratch-lune-output> --scope Research
```

For one direct Fino run, the verifier stages a sibling script with the same
arguments and a fresh output directory. It checks the strict header and the
exact three Lune imports, inserts the Fino script marker and replaces only
those imports with a call to [cli-host.luau](cli-host.luau). The original
parser, compiler call, sorted metadata formatting and five writes stay intact.

The adapter uses Fino's argv, raw streams and filesystem. It maps missing
metadata to `{exists = false}` and `directory` to `dir`. Any call to
`process.exit` fails this success control. The verifier checks the five Lune
digests and requires exactly the same five files byte-for-byte on Fino,
including `RemoteScope = "Foo"` despite the `Research` fallback.

| File | SHA-256 |
| --- | --- |
| `Server.luau` | `b4206ff8ada8233e53f59fcdedd100e8efc969ab2df211c4ddd98bec68f23260` |
| `Client.luau` | `3ea4071d02163e23440ced6697ef4c2a778d179bc1c429789937d611a9db84bd` |
| `Types.luau` | `81bbb11e62021312bbdd5e02513eaabb2ffabad633078fc6214bf22748d27095` |
| `Schema.idl` | `c60e008b61a145cd983e17133bf8d10e6ba4f46da4e2278ce16ea342ba41ed25` |
| `CompileInfo.txt` | `ea9a171370dd377c738cc9adf50adb30b64383fba64969748f7c21bc9f3c6cea` |

Both Fino paths limit schema reads to 4096 bytes. The separate thin caller
checks the same scope override before creating its output directory.
The verifier compares the thin caller's four files (modules and schema)
directly and after relocation. It builds both standalone formats and
moves each executable and a copy of the schema into a separate recipient
tree. It removes the staged project and its build paths before running either
standalone. Both run with no Lune on `PATH`. In each thin caller mode, a
missing schema must fail before the output directory is created.
The verifier compares generated Roblox modules as files, removes its scratch
directory, and needs no network.

The unadapted CLI stops at `require("@lune/stdio")` under Fino because the
registry has no implementation for that module. Strict checking of the
unchanged core reports diagnostics beginning with a nullable `Token?` at
`src/idl/Parser.luau:256`, also observed in Lute. The default checks qualify
runtime file generation only. Checked-project migration, general CLI parity,
execution of the generated code and the 0.1.0 release gate remain out of scope.

## Optional Rust exit qualification

Set `NETRAY_ARCHIVE` and `LUNE` to the local inputs above. Passing
`--exit-host` adds the [Rust example](../../embed_netray_exit.rs) to the
existing checks.

```sh
cargo build --locked --offline -p fino --bin fino --example embed_netray_exit --target-dir target
python3 crates/fino/examples/runtime-compat/netray/verify.py \
  --archive "$NETRAY_ARCHIVE" --lune "$LUNE" \
  --fino target/debug/fino --scratch-parent target \
  --exit-host target/debug/examples/embed_netray_exit
```

The verifier wraps a second copy of the pinned CLI in a function, replacing
the same three imports with the existing filesystem and stream bindings and
a [private process adapter](exit-host.luau). It compares status and both raw
streams with the original on Lune 0.11.2. The other stream must be empty in
each single run.

| Arguments | Status | Output |
| --- | --- | --- |
| `compile Benchmark/RemoteScope.idl --wut` | 1 | 433 bytes on stderr |
| `compile --help` | 0 | 398 bytes on stdout |

Each invocation has a fresh exit token. The adapter closes the worker at
its first yield and accepts only that token and a status of 0 or 1. Nested
help yields from the protected body of `xpcall`. Its error handler cannot
yield. The bad option exits after `xpcall` returns. Scheduler callbacks run
in separate coroutines and must yield through `scope.wait`. They cannot use
this adapter to exit the worker.

Before publishing the outcome, Luau cancels the task scope and checks that
the sleeping sibling is dead, the temporary file and directory are gone,
and the closed owner rejects a new watch. Rust evaluates `return 17` in the
same VM. In the reuse run it calls the same entry again with fresh arguments
and a fresh outcome for nested help, then keeps the first status of 1. The
Rust guard's `Drop` implementation finishes a separate proof log before
`main` returns its `ExitCode`. The verifier checks the log in order. The
example adds no public `process.exit` API. A direct Fino script containing
`return 7` must still exit silently with status 0.
