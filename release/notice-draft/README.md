# Fino notice drafts

Run the generator on macOS or Linux with Python 3.11+ and a native Rust 1.100.1 rustup toolchain. Ubuntu 24.04 x86_64 generates both in the release build workflow, and macOS arm64 gives the same notices. Cargo also needs an existing offline index and cache for the locked graph. Pass the cache directory containing the published `.crate` files, usually a directory beneath Cargo's `registry/cache`. Populate the cache with `cargo +1.100.1 fetch --locked --target aarch64-apple-darwin --target x86_64-unknown-linux-gnu`. Set `crate_cache` to the registry archive directory and `new_draft_dir` to the desired output path.

```sh
rust_toolchain=$(rustc +1.100.1 --print sysroot)
python3 release/notice-draft/generate.py \
  --toolchain "$rust_toolchain" \
  --registry-cache "$crate_cache" \
  --out "$new_draft_dir"
```

The output directory must be new and its parent must exist. One run produces three files for each target and prints the components, the open questions and the build tools it left out:

| File | Use |
| --- | --- |
| `macos-arm64.txt`, `linux-x86_64.txt` | The notices to approve. They hold no revision or host details, so the same lock file and inputs give the same bytes. |
| `*.draft.txt` | The same texts with review context and open questions. |
| `*.source-map.json` | The source, digest and role of each component and text. |

To approve the notices, check the two generated `.txt` files in as `release/notices/macos-arm64.txt` and `release/notices/linux-x86_64.txt`. The release build workflow compares them with a fresh run, so change a text through `inputs.json` or `curated-inputs.json`, not by hand. [Packaging inputs](../README.md)

Use a clean Cargo registry source directory. Extra files, including profiling output from prior builds, cause verification to stop. An isolated `CARGO_HOME` populated by the fetch command above supplies a fresh source directory.

### Reading the evidence

- Cargo's offline, locked, target-filtered `mcp,sqlite` trees establish reachability. The map records the generating Git revision and dirty state, the separate audited runtime baseline, and each package's query memberships and observed release feature sets. The SQLite source selection requires the audited libsqlite3-sys features on each target. To reproduce the same bytes, use the same clean Git revision, generating host triple and pinned toolchain, and write outside the checkout. Each host records its own compiler archive in the maps. `target-normal` means a normal path with proc macros excluded. `proc-macro-path-only` and `build-path-only` describe paths visible after subtracting the smaller trees. Host proc-macro packages carry their notice texts conservatively because they can emit code into a target crate. Shared dependencies may also run on the host. `dev-only` means the package was added by the all-edge query.
- Curated roles flag known native inputs and generated output that may contribute to the executable even when their generators run on the host. The map includes host package notice evidence. The draft includes target-side notice inputs and the Rust standard-library report. Compare these with each target's build records, linked objects and dynamic system dependencies. Treat feature- and platform-specific source inclusion as conservative until that comparison.
- Cargo metadata identifies the source for each package in the target tree. The generator rejects ambiguous or substituted sources. It checks published archives against Cargo.lock and compares their files with the resolved package directories. The map uses archive-relative paths. Each text location records its source URL, file hash, text hash and excerpt lines where applicable. Automatic source comments also record a zero-based byte range with an exclusive end offset. Identical included bytes share one text block, and the map retains all owners and paths. Published notices and leading legal comments are discovery inputs. For assembly sources, the scan follows preprocessor directives in the preamble and retains authorship comments. Copyright lines are search aids. Nested or late source notices that require explicit selection belong in `inputs.json`. The scan screens tests, examples and development paths. The supplemental notices in `curated-inputs.json` are checked against their SHA-256 pins and included byte for byte for every mapped component present in the target inventory, with development-only notices retained in the source map and Rust standard-library supplements in the draft. The local `texts/` directory supplies these bytes.
- The Rust runtime draft renders the pinned standard-library report and carries the license files for its in-tree terms. The map separately pins the complete toolchain report for audit and records distribution URLs and checksums, which the generator compares with its own pins. The installed rustc component manifest identifies the report and license files. Those entries point to the generating host’s compiler archive. Standard-library distribution references use the intended release target. The installed report bytes are checked. Reconcile runtime objects, compiler builtins, unwind and platform libraries against native evidence.

### Native evidence and remaining gates

The Luau checkout fingerprint covers every file under `vendor/luau-analysis`. For each repository-relative path in lexical order, the fingerprint hashes the UTF-8 path, a NUL byte and the 32-byte SHA-256 digest of its contents with CRLF normalized to LF. A change to the vendored tree requires a fresh comparison with the upstream archive before updating the fingerprint. Fino's own native bridge and build script are outside it. The generator rejects license terms in `crates/fino/native`, and the link check rejects an object in Fino's package that comes from neither `crates/fino/native` nor the vendored tree.

Both release targets were linked with a map, compared with the notices and packaged in a rehearsal. The source maps include the object tables. The workflow repeats the comparison for each candidate. [Native evidence and commands](native-evidence.md)

The verified published archives supply the exact MPL-covered parser and generator sources. The included MPL text comes from the pinned parser revision. The derive source package remains available even though its recorded Git commit could not be retrieved. [Parser 3.1.0 source](https://static.crates.io/crates/full_moon/full_moon-3.1.0.crate) · [Generator 0.11.0 source](https://static.crates.io/crates/full_moon_derive/full_moon_derive-0.11.0.crate) · [Pinned parser repository](https://github.com/Kampfkarren/full-moon/tree/1315b2988b5127f619ca81539d4c29b449fbc3db/full-moon)

The pinned AWS-LC supplements supply the parent NOTICE, the s2n-bignum LICENSE and NOTICE, and the jitterentropy LICENSE. The source maps record remaining component-specific questions.

The macOS draft retains the release-pin objc2 workspace statement and includes three supplemental full texts added at a later upstream revision. The maintainer confirmed the older versions' declared licenses, identified other contributors and left attribution completeness open. The maintainer's response on compiled bindings covers rights the project can grant. Upstream does not settle whether Apple's SDK terms allow distributing compiled bindings, or require another notice. The choice for 0.1.0 leaves that open: the macOS archive ships these texts with the workspace statement, and `notify` keeps its FSEvents backend ([#144](https://github.com/joshrotenberg/fino/issues/144)). The approved files for 0.1.0 are in [`release/notices`](../notices). [Later full texts](https://github.com/madsmtm/objc2/commit/ee9a7ada2131f5944b8750428e265c15632f2a19) · [Declared licenses](https://github.com/madsmtm/objc2/issues/826#issuecomment-6103078978) · [Contributor attribution](https://github.com/madsmtm/objc2/issues/826#issuecomment-6107377999) · [Scope of grant](https://github.com/madsmtm/objc2/issues/895#issuecomment-6876834113) · [Compiled bindings](https://github.com/madsmtm/objc2/issues/895#issuecomment-7079277040)

### The browser playground

`playground.py` makes the notices of the WebAssembly module on the documentation site, which are not part of a release archive. It uses the code and the inputs of `generate.py` for the packages in `crates/fino-playground/Cargo.lock`, the Luau sources and the Rust standard library. `fino scripts/playground.luau notices` runs it after a build and compares the result with [the text that the site serves](../../crates/fino-playground/web/THIRD-PARTY-NOTICES.txt).

The parts of Emscripten come from the link map of the module, because the link takes single objects from its libraries. The script stops at a linked library that it does not know and at another version of Emscripten. The license files are pinned by SHA-256. The legal comments at the start of the source of each linked object are added when no license file has them. So the text changes when, for example, the module begins to use the number formatting in libc++, which comes from Ryu and has a license of its own.

| Library | Objects | Component |
| --- | --- | --- |
| `libc.a`, `libc_optz.a` | 181 | musl 1.2.5 and Emscripten |
| `libc++.a` | 19 | libc++ 20.1.8, without the objects with Ryu |
| `libc++abi.a` | 12 | libc++abi 20.1.8 |
| `libunwind.a` | 1 | libunwind 20.1.8 |
| `libcompiler_rt.a` | 2 | compiler-rt 20.1.8, both files written for Emscripten |
| `libdlmalloc.a` | 2 | dlmalloc 2.8.6 and Emscripten |
| `libstubs.a`, `libnoexit.a` | 2 | Emscripten |
