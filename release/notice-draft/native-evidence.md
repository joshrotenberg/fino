# Native notice evidence

The following observations apply to Fino `b7c9c16ac45ec571b599e523f5481dac325c78f8`, locked default features plus `mcp,sqlite`. The Cargo.lock SHA-256 is `76fa0e6b71505153e5cc927db4e64b4ce6dd704cba77b9e8633644f1319f50a1`. The release lanes still need their own artifact and notice comparison at the candidate SHA.

## macOS arm64

On macOS 27.2.1 arm64, Rust 1.100.1 (`20ddd01716a87c0fcf06ae4752d85a4abc15bcdf`) produced a Mach-O executable with SHA-256 `8ade69155bc670db6c53d60c2a21166175916ae614a98ba2bbc751d926ab33c7`. Repeating the link with Apple's link-map option produced a byte-identical executable. From a native checkout, the following commands retain the inputs for a fresh comparison. Supply an absolute path to an empty evidence directory.

```sh
set -eu
export CARGO_TARGET_DIR="$evidence/target"
cargo +1.100.1 build --locked --release -p fino --bin fino --features mcp,sqlite \
  --message-format=json-render-diagnostics > "$evidence/build.jsonl"
cp "$CARGO_TARGET_DIR/release/fino" "$evidence/fino"
cargo +1.100.1 rustc --locked --release -p fino --bin fino --features mcp,sqlite \
  --message-format=json-render-diagnostics -- -C link-arg=-Xlinker -C link-arg=-map \
  -C link-arg=-Xlinker -C "link-arg=$evidence/link.map" \
  > "$evidence/link.jsonl"
cmp "$evidence/fino" "$CARGO_TARGET_DIR/release/fino"
shasum -a 256 "$evidence/fino"
otool -L "$evidence/fino"
python3 release/notice-draft/macos-objects.py "$evidence/link.map" "$evidence/build.jsonl" > "$evidence/objects.tsv"
```

[The recorded object summary](macos-objects.tsv) lists the Cargo artifact identities, sysroot archives and SDK stubs. The map lists 1,046 input records. Of those, 918 contributed a positive-sized symbol under `# Symbols:`. Join object indices to that section before the dead-stripped symbols, then match archive paths to the Cargo artifact filenames. Inline code, constants and generated data can be present through another crate's object. The six dynamic load commands name libc++, Security, CoreFoundation, CoreServices, libiconv and libSystem. The archive contains no copies of these system libraries.

| Component | Evidence from this binary |
| --- | --- |
| Luau | The vendored analyzer contributed `ConstraintSolver.o` through Fino. The native VM contributed `lapi.o` through mlua-sys. Cargo recorded ten Luau static libraries, including the compiler, VM and code generator. The modified analyzer and the packaged VM have separate source and notice entries. |
| AWS-LC | Five jitterentropy, ten ML-KEM, seventeen ML-DSA and forty bignum object entries contributed live symbols. The pinned upstream tree also has an AWS-LC NOTICE and an s2n-bignum NOTICE omitted from the published sys crate. Keep the Fiat terms for inlined code. The source file lists and upstream license distinguish test-only dependencies. |
| SQLite | The binding rlib contributed the C amalgamation object and 4,246 positive-sized symbols from it. The installed Fino runner reported SQLite 3.54.1 and the Fossil SHA `555e07ef33f69a0957d24d8e555b702464a131d6f1607f4c3c1e4551e8e6ca76`. Its 51 compile options include FTS5, RTree and DBSTAT. The SQLite amalgamation's source dedication is distinct from the MIT Rust wrappers. |
| Trust anchors and Unicode data | The binary contains all 112 DER subject-public-key-info byte sequences in webpki-roots 1.0.12. Matching complete byte literals at least 256 bytes long identified four ICU normalizer and three ICU property data files. Examples include 5,308 bytes of the NFC table and 10,644 bytes of the general-category table. Both data crates identify CLDR 49.0.0 and Unicode 18.0.0. |
| MPL parser and generator | Fifteen of sixteen full_moon object entries contributed live symbols. The Luau AST derives Node and Visit, whose implementations are produced by full_moon_derive at build time. An expansion of the locked crate showed the generated Node and Visit implementations for CompoundOp and CompoundAssignment. The 1,380 published parser files and seven published generator files matched the local source directories byte-for-byte. The registry source downloads are the exact source directions for these two versions. |
| Rust runtime | Link-map entries with live symbols came from std, core, alloc, panic_unwind, compiler_builtins, addr2line, gimli, hashbrown, object and rustc-demangle in the compiler sysroot. The standard-library dependency versions come from the compiler's own library/Cargo.lock. The draft supplements the toolchain copyright report with pinned compiler-builtins, backtrace and registry texts. [Compiler library lock](https://github.com/rust-lang/rust/blob/20ddd01716a87c0fcf06ae4752d85a4abc15bcdf/library/Cargo.lock) |

### objc2 framework bindings

The macOS source map ties each framework crate to its verified generated tree, observed release features and package-specific findings from the retained runner above. Upstream identifies Xcode 26.0.1 as the generation source. The Mach-O records SDK 27.2 for the local link. The imports and the notify call site establish use of the generated interface. Optimized constants, ABI layouts and inlined code cannot be assigned file-by-file byte boundaries from the symbol map, so the extent of SDK-derived material in the executable remains unresolved. Reconcile the actual release candidate separately. [Generation version](https://github.com/madsmtm/objc2/blob/7b1abfd750a2cacaea71d6a56ecfb83cb7de560b/crates/objc2/src/lib.rs#L76) · [Source and native findings](https://github.com/joshrotenberg/fino/issues/144#issuecomment-7706279097)

## Ubuntu 24.04 x86_64

The GNU/Linux target graph and its draft texts can be reproduced on another host. Native Ubuntu 24.04 link inputs, inlined-data comparisons, system dynamic dependencies and the exact release binary are pending. Retain the normal release binary, Cargo JSON, native GNU linker map, and `readelf -dW` and `readelf --version-info` output for that lane. Verify the map-producing link against the retained executable. Record any static CRT, libgcc/compiler-runtime and unwind objects with their own source and terms, alongside any dynamic system dependencies. The runner's [build script](../../crates/fino/build.rs) links the compiler's `libstdc++.a` and `libgcc_eh.a` into this target's `fino` binary, so both belong in that record. GCC distributes them under GPL-3.0 with the GCC Runtime Library Exception; confirm that the lane's compiler and its terms are the ones recorded. The lane's `dist` profile also merges every Rust crate into one object before the link, so the map cannot attribute Rust symbols to crates the way the macOS map does. The separate Ubuntu 26.04 Sprite smoke and Alpine arm64 guest do not supply these inputs.
