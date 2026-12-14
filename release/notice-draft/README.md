# Fino notice drafts

Use Python 3.11+ and a native Rust 1.100.1 rustup toolchain. Cargo also needs an existing offline index and cache for the locked graph. Pass the cache directory containing the published `.crate` files, usually a directory beneath Cargo's `registry/cache`. Populate the cache with `cargo +1.100.1 fetch --locked --target aarch64-apple-darwin --target x86_64-unknown-linux-gnu`. Set `crate_cache` to the registry archive directory and `new_draft_dir` to the desired output path.

```sh
rust_toolchain=$(rustc +1.100.1 --print sysroot)
python3 release/notice-draft/generate.py \
  --toolchain "$rust_toolchain" \
  --registry-cache "$crate_cache" \
  --out "$new_draft_dir"
```

The output directory must be new and its parent must exist. One run produces `macos-arm64.draft.txt`, `linux-x86_64.draft.txt` and a corresponding `.source-map.json` for each. Keep these drafts outside the packaging input directory. The approved notice paths are `release/notices/macos-arm64.txt` and `release/notices/linux-x86_64.txt`. [Packaging inputs](../README.md)

Use a clean Cargo registry source directory. Extra files, including profiling output from prior builds, cause verification to stop. An isolated `CARGO_HOME` populated by the fetch command above supplies a fresh source directory.

### Reading the evidence

- Cargo's offline, locked, target-filtered `mcp,sqlite` trees establish reachability. The map records the generating Git revision and dirty state, the separate audited runtime baseline, and each package's query memberships. To reproduce the same bytes, use the same clean Git revision, generating host triple and pinned toolchain, and write outside the checkout. The recorded run used an `aarch64-apple-darwin` compiler host to generate both target drafts. A different host records its own compiler archive in the maps. `target-normal` means a normal path with proc macros excluded. `proc-macro-path-only` and `build-path-only` describe paths visible after subtracting the smaller trees. Host proc-macro packages carry their notice texts conservatively because they can emit code into a target crate. Shared dependencies may also run on the host. `dev-only` means the package was added by the all-edge query.
- Curated roles flag known native inputs and generated output that may contribute to the executable even when their generators run on the host. The map includes host package notice evidence. The draft includes target-side notice inputs and the Rust standard-library report. Compare these with each target's build records, linked objects and dynamic system dependencies. Treat feature- and platform-specific source inclusion as conservative until that comparison.
- Cargo metadata identifies the source for each package in the target tree. The generator rejects ambiguous or substituted sources. It checks published archives against Cargo.lock and compares their files with the resolved package directories. The map uses archive-relative paths. Each text location records its source URL, file hash, text hash and excerpt lines where applicable. Automatic source comments also record a zero-based byte range with an exclusive end offset. Identical included bytes share one text block, and the map retains all owners and paths. Published notices and leading legal comments are discovery inputs. Copyright lines are search aids. Nested or late source notices that require explicit selection belong in `inputs.json`. The scan screens tests, examples and development paths. The supplemental notices in `curated-inputs.json` are checked against their SHA-256 pins and included byte for byte for every mapped component present in the target inventory, with development-only notices retained in the source map and Rust standard-library supplements in the draft. The local `texts/` directory supplies these bytes.
- The Rust runtime draft renders the pinned standard-library report and carries the license files for its in-tree terms. The map separately pins the complete toolchain report for audit and records distribution URLs and checksums from the pinned manifest. The installed rustc component manifest identifies the report and license files. Those entries point to the generating host’s compiler archive. Standard-library distribution references use the intended release target. The installed report bytes are checked. Reconcile runtime objects, compiler builtins, unwind and platform libraries against native evidence.

### Native evidence and remaining gates

The Luau checkout fingerprint covers every file under `vendor/luau-analysis` and `crates/fino/native`, plus `crates/fino/build.rs`. For each repository-relative path in lexical order, the fingerprint hashes the UTF-8 path, a NUL byte and the 32-byte SHA-256 digest of its contents with CRLF normalized to LF. Changes to these inputs require a fresh comparison with the upstream archive and the native build before updating the fingerprint.

The local macOS arm64 binary was byte-identical after repeating its native link with a linker map. This verified bundled SQLite, Luau, native crypto and Rust runtime inputs. Separate byte comparisons identified the CA trust anchors and compiled-in ICU data. The source map includes the local object table. Both release lanes still need the actual candidate binary, matching notices and an archive extraction check. The Ubuntu 24.04 link is pending. [Native evidence and commands](native-evidence.md)

The verified published archives supply the exact MPL-covered parser and generator sources. The included MPL text comes from the pinned parser revision. The derive source package remains available even though its recorded Git commit could not be retrieved. [Parser 3.1.0 source](https://static.crates.io/crates/full_moon/full_moon-3.1.0.crate) · [Generator 0.11.0 source](https://static.crates.io/crates/full_moon_derive/full_moon_derive-0.11.0.crate) · [Pinned parser repository](https://github.com/Kampfkarren/full-moon/tree/1315b2988b5127f619ca81539d4c29b449fbc3db/full-moon)

The pinned AWS-LC supplements supply the parent NOTICE, the s2n-bignum LICENSE and NOTICE, and the jitterentropy LICENSE. The objc2 workspace statement identifies an unresolved attribution and licensing question for bindings generated from the Apple SDK. The source maps record remaining component-specific gaps. Josh owns the first-party license.
