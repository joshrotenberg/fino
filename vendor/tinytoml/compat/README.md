# Private compatibility snapshot

This is the qualified derived engine used by the portable fino.toml adapter.
TL1 consumer/interactive/delivery is accepted. AR3 adds bounded diagnostics with
fresh error-boundary and copied-source checks, followed by its milestone gate.
The cumulative patch retains its original `numeric-errors.patch` filename.
The immutable upstream source/license/provenance are one directory above.
`numeric-errors.patch` is the reviewed source of changes; `tinytoml.lua` is its
checked-in derived output. `manifest.json` hashes the upstream file, patch and
derived bytes. Preserve `../LICENSE` with this MIT-derived code.

From the repository root:

```sh
python3 scripts/toml_compat.py        # apply exact patch in a fresh temp directory and compare
python3 scripts/toml_compat.py --write # regenerate snapshot/hashes after reviewing patch edits
python3 tests/toml_compat_probe.py    # Python integer oracle, embedded/ordinary Lua processes
python3 tests/toml_kinds_probe.py     # kind round trips and independent Python TOML decoding
python3 tests/toml_keys_limits_probe.py # quoted/empty/control/Unicode keys and byte limits
cargo test --offline --locked --test toml_compat
```

Git applies the patch with no index/repository creation and no whitespace fixing.
It is a development/provenance dependency, not a Lua runtime requirement. The
probe copies derived Lua and license/provenance into a temporary directory and
excludes native/ambient module paths. No new package install or download occurs.

Changes reuse upstream token parsing and number formatting:

- Compare already-validated integer digits against signed int64 limits before
  Lua's conversion can round/wrap/drop them. Hexadecimal underscores accept valid
  letter/digit neighbors; existing token syntax checks stay upstream-owned.
- Require native signed 64-bit Lua integers. Qualified hosts are Fino Lua 5.4 and
  installed Lua 5.5; an explicit unsupported-ABI guard is also simulated in tests.
- Emit integers with native tostring, preserve float versus integer output and
  negative zero, reject finite float literal overflow. Explicit inf/nan still
  work; native IEEE rounding and signed underflow to zero remain documented limits.
- Reject non-dot numeric locales on each operation without changing host locale;
  both tostring and a captured standard formatter are checked. Locale probes run
  in external processes, never concurrent Rust VMs in one process.
- Rethrow non-string encoder errors without inspecting/coercing them. Preserve
  useful string errors with encoding context, including messages without a source
  prefix. Real InterruptHandle requests inside parser/encoder retain typed errors,
  prior effects and next-operation recovery. Lua 5.4/5.5's different native nil-
  error representation is respected, not normalized by the compatibility layer.

The `kinds-2` extension marks arrays/objects with weak side metadata (plain mutable
tables, no public metatables/length fields), including decoded empty/implicit
objects and table arrays. Shallow constructors preserve child identities. Shape
checks reject sparse/mixed keys; unmarked empty tables default to objects.
Upstream temporal callbacks now create tagged plain kind/text tables; encoding
revalidates edits with upstream date parsing. Ordinary strings always stay strings,
including date-looking text. Fractions/offsets remain text, with upstream short-
time normalization. Private `kind` exposes the tag for qualification/adapter use.
Two narrow parser fixes restore an array's parent state inside inline tables and
stop space-separated datetimes at existing token delimiters. No lexer replacement.

The `keys-limits-3` extension routes inline keys through upstream escape_key and
uses standard Unicode control escapes. String mode enforces max_filesize bytes
before UTF-8/parser scanning, including zero/exact/over limits, and rejects invalid
limits. The upstream private 100 MB default remains; the future adapter supplies
16 MiB explicitly. Independent Python TOML decoding verifies key output.

All nine selected baseline hazards have focused corrected evidence. The
`adapter-errors-4` extension exposes shape/temporal snapshot helpers and an
optional private expected-failure callback, retaining raw string-error behavior
when absent. Public encoding opts into exact unexpected-string propagation through
the inner protected call. No global error mode or heuristic classification. The
portable adapter owns public arity/raw validation/resources and lazy help.
The accepted TL1 consumer/interactive/delivery evidence remains in the current
contract and progress log, alongside the AR3 follow-up verification.
See [the current contract](../../../docs/toml.md) and progress log.

The `bounded-errors-5` extension bounds diagnostic source windows, fragments,
paths, filenames and prose before assembly. The source window is at most162 bytes,
with160 retained raw content bytes and existing control escaping. Fragments/paths
retain80 bytes, prose1024, and the assembled syntax-failure payload stays within
4096 bytes. Existing real line metadata and private marker/error ownership apply.
The two diagnostic locators use single linear character-class searches, retaining
native no-match errors with bounded copied text. UTF-8 clipping keeps code points
whole for valid fragments and preserves pre-existing byte-oriented echoes.
All four key/table path joins use a bounded traversal. The exact contract and
cross-host/embedding evidence are in [AR3](../../../docs/toml-diagnostics.md).
