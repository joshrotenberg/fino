# General-purpose TOML — TL1 qualification and API contract

> **Historical note.** This page documents `require("fino.toml")` in the [pinned Fennel prototype](https://github.com/joshrotenberg/fino/blob/f2be523b0f0f0a03a2bf72409d6c0ccf620d4c37/docs/toml.md). For Luau, see [`@fino/toml` in the README](../README.md#encode-and-decode-toml).

Selected November 6, 2026: reusable TOML support from scripts, ordinary-function
tasks, REPL and embedding. This is independent of static fino.toml project parsing
and executable fino.fnl loading; neither project contract changes here.

Status: **TL1 accepted November 6, 2026 after the fresh full gate**. Ordinary
`require("fino.toml")` is available with lazy Runtime loading and actual-function
help metadata. The original six upstream files are unchanged, with a reproducible
derived parser/encoder and focused cross-host evidence. The ordinary script/task workspace has source/live interaction and compiled/
relocated/copied-executable delivery coverage. The selected queue is complete;
stop and pause the saved cadence for the next human scope decision.

The November 7 audit follow-up is selected in the current ROADMAP queue.
[AR3's bounded diagnostic contract](toml-diagnostics.md) defines the next derived
engine change. AR3-A records design/source scope and AR3-B implements the bounded
derived diagnostics. Fresh AR3 milestone verification follows the implementation.

## Upstream evidence and pin

Prefer [FourierTransformer/tinytoml](https://github.com/FourierTransformer/tinytoml)
as the baseline to qualify. It is pure Lua generated from Teal, MIT licensed,
and provides string parsing, temporal conversion hooks and a basic encoder.
Pin the actual August 16, 2026 commit
`5517aa5d398ae0c992799decc460ec253a62552a`, rather than a moving branch or the
rockspec's release tag. The [manifest](../vendor/tinytoml/manifest.json) records
original Git blob identities and SHA-256 hashes for the unchanged Lua source,
license, README, rockspec and two upstream test harnesses. Those harnesses mention
native test dependencies; they are provenance, not runtime requirements or tests
we claim to have run. The raw engine requires no native extensions/global install.

| Candidate | Evidence / decision |
| --- | --- |
| [Tinytoml pinned source](https://github.com/FourierTransformer/tinytoml/tree/5517aa5d398ae0c992799decc460ec253a62552a) | Recent Lua 5.5 CI update; documented TOML 1.1 parser/encoder, UTF-8 validation, bounded nesting and temporal conversion hooks. Prefer its parser architecture, but **not safe to expose unchanged** after our probes. Upstream conformance/speed claims are not our verification. |
| [toml2lua](https://github.com/olegpustovit/toml2lua) | Pure Lua fork; observed commit 4223ffb96680e98b12b0670ccca55b7a2f3febe6. Raw tests also accept oversized/wrapped integers; source converts numeric-looking bare keys to numeric Lua keys, and encoding empty objects dropped a field. Do not select it as an automatic fallback. Rejected candidate remains only in ignored local observations, not bundled. |
| [jonstoler/lua-toml](https://github.com/jonstoler/lua-toml) | Upstream documents TOML 0.4 and no dates; inadequate baseline for a new general-purpose codec. |
| [LebJe/toml.lua](https://github.com/LebJe/toml.lua), toml-edit and tomlua | Native binding approaches; native module/ABI work is deferred. Do not reopen it or silently substitute the existing Rust manifest parser. |
| [tomltools](https://github.com/mbfoss/tomltools) | Cached upstream docs describe a pure-Lua alternative; connected API returned 404 for this repository, so no immutable source/license pin was obtained. Do not infer compatibility from the cached README. |

## Reproduced baseline observations

`python3 tests/toml_design_probe.py` verifies exact unchanged contents, copies the
tree outside the checkout, and runs it in Fino Lua 5.4 and installed ordinary Lua
5.5 with ambient/native module paths excluded. String parsing/encoding runs with
io.open forbidden after loading. The probe verifies ten baseline observations:
normal nested/inline tables and table arrays, quoted keys, booleans/mixed arrays,
native int64 endpoints, all four temporal hooks, special floats, and rejection of
duplicate/trailing/invalid-date/invalid-UTF-8/repeated-table/malformed-array inputs.
It also deliberately verifies these **upstream hazards**, not public success rules:

1. Decimal 9223372036854775808 parses successfully but drops the value.
2. Decimal -9223372036854775809 rounds to the signed minimum.
3. Hex 0xffffffffffffffff wraps to -1.
4. Empty arrays and empty tables lose their distinct kinds.
5. Encoding an ordinary date-looking string changes it into a date token.
6. An inline table inside an array with a space-containing key encodes invalid TOML.
7. Encoding Lua float 1.0 reparses as an integer.
8. max_filesize does not bound string-mode input.
9. The encoder's internal pcall replaces an unexpected error object rather than
   preserving it; typed cancellation must be tested through the actual adapter.

Local output is in target/toml-qualification/observations.json. This is a small
qualification corpus, not the entire upstream toml-test suite. Both successful
and failed candidate observations must remain visible. The immutable baseline is
not registered with Runtime and its defaults are not accepted for application use.

## Public boundary — implemented slice, TL1-C1

Use ordinary `require("fino.toml")`, with lazy Runtime loading and a portable
pure-Lua adapter. Reuse a qualified upstream parser/encoder; do not write another
TOML lexer, serializer, package resolver or schema framework. A narrowly reviewed
compatibility patch is allowed when required for the demonstrated defects:
preserve the original pin/notices, keep a separate reproducible patch/derived
engine and verify its relationship to upstream. If fixing it requires replacing
the parser/encoder wholesale, stop that approach and reselect before integration.

Public functions are decode(text), encode(value), array(values?), object(values?)
and temporal(kind,text), with these contracts:

- decode/encode return exactly value,nil or nil,failure, with a plain kind/message
  failure and real upstream location information only when available. Bad API
  arity/types raise clear usage errors. No printing, file reads, host exit,
  implicit project loading or callback hooks. Unexpected error values and actual
  typed interruption must propagate unchanged.
- Native mutable arrays and string-keyed tables; explicit empty-container kind
  must survive decoding and later encoding without public length fields. Use
  shallow-copy array/object helpers like fino.json. Root encoding requires an
  object/document; nil means absent, with no fabricated TOML null. Reject sparse/
  mixed-key/cyclic tables and unsupported functions/userdata/threads, with raw
  validation and no user getters/iteration/encoding metamethods.
- Preserve the four temporal kinds as explicit inspectable typed values; ordinary
  strings remain strings, including date-looking ones. Use the existing engine's
  temporal parsing for construction/validation; no timezone conversion, epoch
  guessing, system clock dependency or handwritten date parser. Validate edits
  at encoding. This is a value codec, not a comment/format-preserving editor.
- On qualified Lua 5.4/5.5, preserve native signed 64-bit integers and integer/
  float distinctions; reject unrepresentable integer tokens rather than wrapping,
  rounding or dropping fields. Finite float literals use native IEEE approximation
  (including signed underflow to zero), but finite overflow must fail instead of
  becoming an implicit infinity. Preserve negative zero; define
  infinities/NaNs, locale and long temporal-fraction policies through probes.
  Do not inherit JSON's safe-integer bound silently or promise arbitrary precision.
- Require valid UTF-8. Preserve dotted/quoted/empty keys, mixed element types,
  nested/inline tables, arrays of tables and distinct empty kinds semantically.
  No canonical ordering, comment preservation or byte-identical round trips.
  A silent type/value change is never an accepted encode/decode result.
- Start with explicit 16 MiB input/output and 128-container-depth adapter limits;
  validate string length before parsing and raw structure before encoding.
  Explain post-allocation/output checks and parser nesting limits honestly;
  this is not a resource sandbox. Do not mutate the host's numeric locale.

## Completed TL1 queue

1. **TL1-A — complete:** primary-source comparison, immutable baseline/notices
   and reproducible cross-host raw hazards retained as regression evidence.
2. **TL1-B — private compatibility proof complete:** numeric/error, container/
   temporal and inline-key/string-size patches proven below. The immutable source
   and cumulative exact patch retain positive/negative cross-host evidence. This
   is bounded qualification, not full upstream conformance or public API acceptance.
3. **TL1-C — complete:** public pure-Lua module/lazy loaders, actual function
   metadata and a real file-inspection workspace with script/two task forms,
   source/live/query and native error/cancellation tests.
4. **TL1-D — complete:** source/compiled scripts, static/executable tasks, live
   REPL/help/source/completion/inspection and public embedding identities; real
   signal/native typed cancellation/recovery; copied binary and complete explicit
   ordinary-Lua artifact/license/patch delivery; fresh full gate passed. Stop
   for new scope rather than implementing another capability.

Preserve the implemented JSON library and both project formats. No automatic
TOML CLI mode, task DSL, new native loader, event loop, provider or D1–D4 work.

## Numeric/error proof — TL1-B1

[Compatibility source and exact patch](../vendor/tinytoml/compat/README.md) leave
the original six upstream files byte-identical. `scripts/toml_compat.py` applies
the patch in a fresh directory and verifies derived/source/patch hashes. Runtime
delivery will use a qualified derived engine directly; no Git or patch tool is
required by Lua consumers. No public loader is registered by this slice.

`tests/toml_compat_probe.py` generates 693 deterministic valid/invalid integer
tokens using Python's integer arithmetic as an independent range/representation
oracle. It exercises both Lua hosts outside the checkout, integer round trips,
invalid tokens nested in arrays/inline tables, float kinds/round trips, negative
zero, finite overflow, explicit inf/nan, signed underflow, ordinary numeric strings,
long temporal fractions, error objects and actual comma-locale rejection/recovery.
These are focused observations, not the entire upstream conformance suite.

Three Rust regressions verify no accidental public module/check/compile effects,
actual unexpected-object identity and real native InterruptHandle errors inside
the encoder's protected call and parser scanner, with prior effects and successful
subsequent calls. The codec requires native signed int64 and dot-decimal numeric
locale; it changes neither. Explicit nil-error handling follows each host's VM
representation. Format/comment/order preservation and arbitrary precision remain
outside this value codec. See progress for newly executed checks and limitations.

## Container/temporal proof — TL1-B2

The private `kinds-2` snapshot extends the same cumulative exact patch (its filename
remains `numeric-errors.patch`). The upstream files remain byte-identical. No
runtime loader or public `require("fino.toml")` exists yet.

- Every decoded document/table is marked as an object, every array/table-array
  as an array, including empty values at any tested nesting level. Weak side
  metadata retains no discarded values and adds no table fields or metatables.
  Values remain editable native Lua tables. Append/remove/clear preserves kind;
  invalid sparse/mixed keys fail rather than disappearing during encoding.
- Private array/object constructors make shallow copies, preserving child
  identities. Explicit construction can reclassify an empty container. Unmarked
  empty tables default to objects; a plain Lua copy does not transfer hidden
  kind metadata. Root encoding requires an object/document.
- Temporal conversion hooks produce editable plain `{kind=..., text=...}` values
  with an explicit weak temporal tag. The four kinds use upstream names:
  `datetime`, `datetime-local`, `date-local`, `time-local`. Field-name lookalikes
  are ordinary objects. Encoding revalidates the complete token and requested
  kind through upstream date parsing, rejecting invalid dates, token injection,
  mismatched kinds, extra/missing fields and metatables. No clock/epoch/timezone
  conversion occurs. Text preserves fractions and offsets; upstream TOML 1.1
  short-time normalization adds omitted seconds (`07:32` becomes `07:32:00`).
- Ordinary strings always use string escaping. Date-looking text, including an
  invalid date, stays a string at root/nested/array positions. Temporal values
  alone use unquoted temporal tokens. No guessing from string content remains.
- Two small state/token fixes are necessary for these round trips: array closure
  restores the recorded parent state inside inline tables, and a space-separated
  datetime stops at the existing token delimiters in arrays/inline tables. These
  reuse the parser's current state machine/token patterns, not a new lexer.

`tests/toml_kinds_probe.py` runs copied-source fixtures in both Lua hosts with
native/ambient paths excluded and codec file reads forbidden. Repeated round
trips, edits, nested/table arrays, invalid shapes/temporals, shallow identities,
hook rejection and weak-metadata collection pass. Python's independent `tomllib`
confirms a TOML 1.0 subset's actual empty/temporal/string output types. Rust tests
exercise retained live embedding values and real native interruption during
temporal revalidation with prior edits, typed error identity and recovery.
The numeric/error probe remains required; its long-fraction assertion now checks
the explicit temporal fields. The original raw probe still verifies its original
hazards unchanged. No full upstream conformance/other-platform claim is made.

The later TL1-B3 proof below completes the selected private compatibility checks.
Public adapter/resource and interactive/delivery acceptance are still required.


## Inline keys and string-input limit proof — TL1-B3

The private `keys-limits-3` snapshot extends the same reproducible cumulative patch:
inline object keys now call upstream `escape_key`, sharing document-field quoting
and UTF-8 rejection. String control escaping uses standard `\u00xx` rather than
`\xhh`, so this output also decodes independently with Python's
TOML 1.0 reader. Quoted/empty/dotted/control/Unicode keys retain literal identities
inside arrays/inline objects and nested document paths; ordering is unspecified.

String mode now enforces `max_filesize` in **bytes** before UTF-8 validation/parser
scanning, accepting the exact boundary and rejecting one byte above it. An explicit
limit must be a finite nonnegative integral number within native signed int64;
zero accepts only empty input. This private engine retains its upstream 100 MB
default. The future adapter will always supply its selected 16 MiB limit and still
needs its own API/type/depth/cycle/output limits; this is not a memory sandbox.
The input string is already allocated, and encoded-output length is checked after
allocation in the future adapter. File-mode ownership is unchanged and will not
be exposed by the public string codec.

`tests/toml_keys_limits_probe.py` copies source/notices/patch outside the checkout,
runs both Lua hosts with codec file reads forbidden, and independently checks
emitted keys/values using Python tomllib. It covers 54 keys, repeated nested round
trips, invalid UTF-8 keys, exact/over/zero/multibyte/16 MiB boundaries, invalid size
options, pre-scanner rejection, unexpected key-serializer/scanner error identity
and recovery. The Rust parser-cancellation regression now also proves the size
failure occurs before the actual native scanner callback while the within-limit
call still retains native Interrupted identity/prior effects/recovery. All earlier
numeric/error/kind probes remain required; the unchanged raw baseline deliberately
continues to reproduce its original hazards.

Next: TL1-C's portable public adapter with strict arity and ordinary returned
errors, raw validation/resources, lazy Runtime loaders/help and a real consumer,
then the interactive/delivery/full-gate acceptance. No public module exists yet.


## Public module contracts — TL1-C1

```lua
local toml = require("fino.toml")
local value, failure = toml.decode('items=[]\nwhen=2024-02-29\ntext="2024-02-29"')
assert(not failure)
value.when.text = "2020-02-29"
local text, encode_failure = toml.encode(value)
```

- `decode(text)` and `encode(value)` require exactly one argument. Decode requires
  a string; bad arity/types raise a usage error. An unsupported encode value,
  including explicit nil or a non-object root, is an ordinary encode failure.
  Success/failure always returns exactly two values: `value,nil` or `nil,failure`.
  Failures are plain `{kind="decode"|"encode", message=...}` with optional `line`
  only when the upstream parser provides it; no invented source spans/columns.
- `array(values?)` and `object(values?)` return one shallow copied tagged table.
  No argument or explicit nil creates an empty container. Bad arity, keys, UTF-8
  or metatables raise usage errors. Nested values are validated by encode, so
  shallow helpers preserve original child identities. `temporal(kind,text)`
  requires exactly two strings and returns one tagged plain kind/text value;
  invalid text/kind raises a usage error. There is no TOML null or public engine
  options/callbacks. The five functions are ordinary reusable Lua functions.
- Raw snapshots reject metatables, cycles, unsupported types, invalid UTF-8 and
  sparse/mixed arrays before encoding, without getters/iteration/length hooks.
  Original caller tables and child identities are untouched. Decoded values are
  mutable; future operations validate edits. Temporal field-name lookalikes remain
  objects. The existing engine owns the one weak kind registry and date parsing.
- Depth 128 counts the document root as the first container; temporal scalars do
  not add a container. Encoding validates the entire graph before the serializer.
  Decoding bounds the parser's separate array/inline stacks and validates combined
  object/array depth afterward, including implicit dotted/header tables. This
  post-decode check and post-allocation 16 MiB output bound are not memory limits.
  Input is bounded at 16 MiB before UTF-8/parser work; locale is checked without
  mutation. Existing native int64/float/special-float/underflow/negative-zero and
  temporal fraction policies above remain unchanged.
- Expected parser/shape/date failures use a private per-operation callback and
  identity marker, with no string-message heuristics or global error-mode state.
  Arbitrary unexpected errors, including strings resembling TOML failures,
  propagate unchanged. Public encoding opts into preserving unexpected strings
  through the engine's inner protected call. Raw private calls retain their older
  diagnostic behavior. The exact upstream-derived patch documents these internal
  hooks; they are not public options. Actual native interruption stays typed,
  retaining earlier effects and allowing recovery.
- Runtime creation registers lazy loaders only. Check/compile of a require does
  not evaluate either module. Require follows ordinary cache/preload precedence
  and each VM owns its values/registry. Help metadata is attached to the actual
  functions on require; no new global or project discovery is introduced.

`tests/toml_api.rs` exercises API corpus, lazy/cache/VM/metadata behavior,
unexpected errors (including strings), native parser/encoder cancellation and
recovery. `tests/toml_api_probe.py` runs that corpus against copied ordinary Lua
modules in both hosts with complete original vendor/notices/patch evidence,
ambient/native paths excluded, plus external comma-locale rejection/recovery.
This focused boundary proof is not the remaining task/REPL/compiled/copy-delivery
acceptance. The earlier sections describe historical private checkpoints; their
no-public-module statements apply to those checkpoints, not this current slice.


## File-inspection consumer — TL1-C2

[The TOML workspace example](../examples/toml/README.md) defines ordinary
`toml_tools.read(path)` and `toml_tools.run(path)` functions. `read` returns exactly
`workspace,nil` or `nil,failure`; usage mistakes raise before I/O. It opens a
literal caller-relative filename in binary mode, reads at most 16 MiB plus one
byte, and attempts close before codec loading/decoding. Expected file errors retain
native message/code with a read kind, operation and path. Codec failures preserve
their data contract plus the file path. Unexpected thrown values, including native
interruption, propagate without coercion; the example documents read/close error
priority and partial effects. Blocking native I/O has no new async-cancel promise.

The workspace holds the actual decoded mutable value and literal input path.
Its documented `encode()` closes over the workspace and reads its current value,
so nested edits or replacement remain live. It returns the codec's exact two
values; no file write, reread or automatic reload. `run` returns one workspace or
raises expected failures for script/task status, keeping the reusable data-return
function separate from presentation.

`inspect.fnl`, a static `fino.toml` task and the separate nested `fennel/fino.fnl`
task all call that same function. The nested manifest avoids format ambiguity;
data cwd and module paths retain normal runner/project behavior. Import/help/
listing do not initialize TOML or read data; the Fennel setup retains its explicit
evaluation policy. Checks use broken task modules, poisoned codec loaders/I/O and
startup files, plus other-cwd literal filenames, empty/malformed/missing/oversize
inputs, source check/compile, piped -i, and actual script/both-task/public-host
PTYs for return identity, completion, help/source/inspection and mutable temporal
round trips. Rust fixtures cover actual file embedding, original references,
shallow closure behavior, I/O cleanup/errors and typed native read interruption.

That source/live checkpoint left compiled/relocated/copy delivery, remaining
signal checks and the final gate for TL1-D, now completed below.


## Delivery verification — TL1-D

[Explicit artifact instructions](../examples/toml/README.md#explicit-ordinary-lua-delivery)
include generated consumer Lua, the portable adapter/derived engine, and the
complete original vendor/license/provenance/compatibility patch tree. Compilation
does not bundle dependencies or create parents; no new project format is added.
`tests/toml_delivery_pty.py` compiles and relocates temporary consumer artifacts,
removes only temporary copied source examples, excludes ambient/native/checkout
Lua paths, and verifies the same consumer under copied Fino and ordinary Lua.
There are no Fennel source files in the artifact, and ordinary Lua loads no Fennel
runtime. Original upstream files and every copied license/manifest/patch/engine
byte match; the executable copy matches the built binary. No host checkout is
moved/deleted or global package installed.

The fixture exercises mutable temporal/container/string round trips, exact helper
returns, replacement/invalid edits, malformed input lines, native missing-file
failures and unchanged input files. Python tomllib independently confirms produced
TOML types, including empty arrays/objects and date-looking strings. Compiled -i
retains workspace/result identity. Copied-executable source/task/query/check/
compile cases preserve effect boundaries; fresh full-gate source fixtures also
exercise poisoned lazy codec/task/I/O/startup dependencies.

Two real Ctrl-C rounds are synchronized inside the numeric serializer during an
actual workspace encode, beneath the engine and public codec protected calls.
The fixture restores the formatter, rethrows the original interruption, verifies
earlier edits and performs a successful encode/decode afterward. This complements
the native typed decoder/encoder/read callbacks in Rust tests; it does not promise
async cancellation while standard native I/O blocks. Other-platform/ABI/full
upstream-conformance and comment/order preservation claims remain outside scope.


## Acceptance checkpoint — November 6, 2026

All 45 current ROADMAP gate commands plus exact patch reconstruction passed in a
fresh unchanged-source run: 161 Rust tests and one rustdoc example, strict locked/
offline Clippy/fmt/build/warnings-denied rustdoc, all 33 PTY suites and seven probes.
This includes both Lua-host API/locale/numeric/kind/key/raw evidence and the new
source/live workspace and compiled/copy delivery suites. No failed final check or
production code change was needed in the delivery slice. Evidence is recorded in
`docs/progress.md`; acceptance is limited to the documented host/ABI/locale/value/
resource contracts, not full upstream conformance or release/platform claims.
The queue is complete; no new scope is selected and the cadence stops for a human
scope decision with saved settings retained.
