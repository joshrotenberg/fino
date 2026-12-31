# Native notice evidence

The observations come from rehearsals of Fino with locked default features plus `mcp,sqlite` and Rust 1.100.1 (`20ddd01716a87c0fcf06ae4752d85a4abc15bcdf`): macOS at `1baf864b748154f34475f287b2e5d98dc124983f` with Cargo.lock SHA-256 `76fa0e6b71505153e5cc927db4e64b4ce6dd704cba77b9e8633644f1319f50a1`, and Linux at `2112779bace41a520dde168ad300b6093a24f178`, the branch of [#387](https://github.com/joshrotenberg/fino/pull/387), with `d4dfc1ce5606aea00c96db8cc6bd4986ee81f92653175662bb8fa8886c8ac224`. The [candidate workflow](../../.github/workflows/release-candidate.yml) records the same evidence for every candidate in its `qualification-*` artifacts: the Cargo JSON, link map, object summary and dynamic dependencies. Both links gave the same executable with and without the map option. The macOS runner was built on a hosted macOS 15 machine and the Linux runner in the [Ubuntu 22.04 image](../linux-builder/Dockerfile) on a hosted Ubuntu 24.04 machine. A digest depends on the build path, so another machine gives another one.

`link-objects.py` summarizes a map from Apple's linker or LLD and compares it with a notice file:

```sh
python3 release/notice-draft/link-objects.py "$evidence/link.map" "$evidence/build.jsonl" \
  --notices "$new_draft_dir/linux-x86_64.txt" > "$evidence/objects.tsv"
```

It fails when a linked Cargo package or static archive has no entry in the notices, or when an object has no known origin. The Linux map does not name Rust crates, because the `dist` profile merges them. The summary cannot see inlined code, constants or generated data that reach the executable through the object of another crate, so the notices keep every package in the target graph.

## Both targets

| Component | Evidence |
| --- | --- |
| Trust anchors and Unicode data | Both executables contain all 112 DER subject-public-key-info byte sequences in webpki-roots 1.0.12. Matching complete byte literals at least 256 bytes long identified four ICU normalizer and three ICU property data files. Both data crates identify CLDR 49.0.0 and Unicode 18.0.0. |
| SQLite | The binding package contributes the C amalgamation. The runner reports SQLite 3.54.1 and the Fossil SHA `555e07ef33f69a0957d24d8e555b702464a131d6f1607f4c3c1e4551e8e6ca76`. The compile options include FTS5, RTree and DBSTAT, which are part of the amalgamation. Its public domain dedication is distinct from the MIT Rust wrappers. |
| MPL parser and generator | The Luau AST derives Node and Visit, whose implementations are produced by full_moon_derive at build time. An expansion of the locked crate showed the generated Node and Visit implementations for CompoundOp and CompoundAssignment. The generator compares every published file with the resolved source directories. The registry source downloads are the exact source directions for these two versions. |

## macOS arm64

The runner has SHA-256 `cbbe85539e2ecb639f5f477517e0b004b30d8a4d53d60708c594374e306000b8` and was linked on macOS 15.8.3 with SDK 15.5. [The object summary](macos-objects.tsv) lists 1,046 input records, of which 920 contributed a symbol with a size. The six dynamic load commands name libc++, Security, CoreFoundation, CoreServices, libiconv and libSystem. The archive contains no copies of these system libraries.

| Component | Evidence from this binary |
| --- | --- |
| Luau | The vendored analyzer contributes through Fino, and the VM, compiler and code generator through mlua-sys. The modified analyzer and the packaged VM have separate source and notice entries. |
| AWS-LC | 172 of 185 objects contributed symbols. The pinned upstream tree has an AWS-LC NOTICE and an s2n-bignum NOTICE that the published sys crate omits. The notices keep the Fiat terms for inlined code, and AWS-LC's LICENSE lists its CC0 contributions. |
| Rust runtime | Symbols came from std, core, alloc, panic_unwind, compiler_builtins, addr2line, gimli, hashbrown, object and rustc-demangle in the compiler sysroot. The versions come from the compiler's own library/Cargo.lock. The notices supplement the toolchain copyright report with pinned compiler-builtins, backtrace and registry texts. [Compiler library lock](https://github.com/rust-lang/rust/blob/20ddd01716a87c0fcf06ae4752d85a4abc15bcdf/library/Cargo.lock) |

### objc2 framework bindings

The macOS source map ties each framework crate to its verified generated tree and observed release features. Upstream identifies Xcode 26.0.1 as the generation source. The rehearsal binary has one symbol from objc2-core-foundation, the 28-byte handwritten helper `array::failed_creating_array`, and none from objc2-core-services. An earlier local link on macOS 27.2.1 gave the same result. The FSEvents imports and the notify call site establish use of the generated interface. Optimized constants, ABI layouts and inlined code cannot be assigned to a source file from the symbol map, so the extent of SDK-derived material in the executable remains unresolved. [Generation version](https://github.com/madsmtm/objc2/blob/7b1abfd750a2cacaea71d6a56ecfb83cb7de560b/crates/objc2/src/lib.rs#L76) · [Source and native findings](https://github.com/joshrotenberg/fino/issues/144#issuecomment-7706279097)

## Linux x86_64

The runner has SHA-256 `f1b9bd62abc50da16e069750bbfa479a3d68896a13d60965a37e2f6e6c30d6df`. It was linked by LLD with the Ubuntu packages gcc-11 11.4.0-1ubuntu1~22.04.5 and libc6-dev 2.35-0ubuntu3.20. It needs libc, libm and ld-linux at run time, with glibc 2.34 or newer. The `dist` profile merges the Rust crates into one object, so [the object summary](linux-objects.tsv) names only the packages with C, C++ or assembly code and counts loaded bytes. The Cargo graph supplies the Rust packages.

| Component | Evidence from this binary |
| --- | --- |
| GCC runtime | The [build script](../../crates/fino/build.rs) links `libstdc++.a` and `libgcc_eh.a`, the latter under the name `libgcc_s.a`. 100 libstdc++ objects and two libgcc_eh objects are in the executable. GCC distributes both under GPL-3.0-or-later with the GCC Runtime Library Exception. `cp-demangle.o` comes from libiberty, whose file header allows linking it into any program. |
| libstdc++ parts with other terms | The headers carry Hewlett-Packard and Silicon Graphics notices, which the notices include. `floating_from_chars.o` (fast_float) and `floating_to_chars.o` (Ryu) are not linked. `link-objects.py --notices` fails when a change to Fino links them. |
| C startup files | `Scrt1.o`, `crti.o` and `crtn.o` come from glibc, whose LGPL headers for these files add permission to link them into any program. `crtbeginS.o` and `crtendS.o` come from GCC under the same exception as its runtime. |
| AWS-LC | 168 objects, among them five jitterentropy, 20 ML-KEM, 18 ML-DSA and 29 bignum objects. |
| Luau and SQLite | 69 analyzer and bridge objects through Fino, 96 VM, compiler and code generator objects through mlua-sys, and the SQLite amalgamation. |

The Alpine arm64 guest does not supply any of these inputs.
