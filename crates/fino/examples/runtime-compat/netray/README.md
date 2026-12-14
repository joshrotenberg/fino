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

`CompileInfo.txt` must report `RemoteScope = "Foo"`. The Fino caller passes the
same `Research` fallback and asserts the effective scope in the compiler
metadata before creating the output directory. It reads at most 4096 bytes of
schema and writes four files after compilation succeeds. The verifier checks
the reference SHA-256 digests and compares the four files byte-for-byte.

| File | SHA-256 |
| --- | --- |
| `Server.luau` | `b4206ff8ada8233e53f59fcdedd100e8efc969ab2df211c4ddd98bec68f23260` |
| `Client.luau` | `3ea4071d02163e23440ced6697ef4c2a778d179bc1c429789937d611a9db84bd` |
| `Types.luau` | `81bbb11e62021312bbdd5e02513eaabb2ffabad633078fc6214bf22748d27095` |
| `Schema.idl` | `c60e008b61a145cd983e17133bf8d10e6ba4f46da4e2278ce16ea342ba41ed25` |

The verifier runs the caller directly, builds both standalone formats, and
moves each executable and a copy of the schema into a separate recipient
tree. It removes the staged project and its build paths before running either
standalone. Both run with no Lune on `PATH`. Each Fino mode checks that a
missing schema fails before the requested output directory is created.
The verifier compares generated Roblox modules as files, removes its scratch
directory, and needs no network.

The original CLI stops at `require("@lune/stdio")` under Fino because the
registry has no implementation for that module. The fixture uses a thin caller
with Fino's host and filesystem providers. Strict checking of the unchanged
core reports upstream diagnostics, beginning with a nullable `Token?` at
`src/idl/Parser.luau:256`, also observed in Lute. The result qualifies runtime
file generation only. Checked-project migration, CLI parser and help parity,
Fino `CompileInfo.txt`, execution of the generated code, and the 0.1.0 release
gate are outside this fixture.
