# JSON through an ordinary Lua library — C2 contract

Status, November 5: C2 complete. Fresh full gate passed 137 Rust tests, 29 PTY
suites, two qualification probes and strict Rust checks. Scripts/tasks/REPL/
embedding, copied release and relocated ordinary Lua are verified; see
[progress.md](progress.md) for results and limits.

## Package choice before implementation

Select the unchanged encoder/decoder factories from
[grafi-tt/lunajson](https://github.com/grafi-tt/lunajson), pinned at
`e3a9666eb1275741e887e29926b144f8daee3bef` (February 21, 2026). This is an
upstream commit snapshot in the 1.2.3 lineage, not a newly published release.
Keep the MIT license, README, changelog, source paths, SHA-256 hashes and original
Git blob identities in [vendor/lunajson](../vendor/lunajson/manifest.json).
The two self-contained factories need neither the SAX module nor native code.
Do not patch upstream or implement another parser/encoder.

| Candidate | Fit for Fino | Decision |
| --- | --- | --- |
| [rxi/json.lua](https://github.com/rxi/json.lua/blob/master/README.md) | Small pure-Lua module, but decoded nulls become nil and are lost; no explicit empty-container boundary | Do not select: preserving null/array positions would need additional parser work |
| [dkjson 2.11](https://dkolf.de/dkjson-lua/documentation) | Maintained pure-Lua option with explicit null and container metatables; its [documented history](https://dkolf.de/dkjson-lua/) includes comment extensions and customizable encoding callbacks | Viable, but prefer strict decoding and factories without callback/metatable encoding behavior for this boundary |
| [Lunajson pinned source](https://github.com/grafi-tt/lunajson/tree/e3a9666eb1275741e887e29926b144f8daee3bef) | Pure Lua, strict whole-document decode, explicit null sentinel and array length support; small standalone encoder/decoder factories | Select; qualify actual bytes and wrap unsafe table-shape defaults with a thin adapter |

No speed or entire upstream conformance claim is inferred from upstream
benchmarks. The selected snapshot includes current upstream changes rather than
assuming the older rock release has identical contents. Package lookup initially
used the wrong repository name and returned 404; corrected to the primary
grafi-tt repository. GitHub's connector did not expose tags, so the immutable
commit and file/blob contents establish the pin.

## Selected public boundary

Ordinary `require("fino.json")` supplies `encode`, `decode`, `array`, `object`
and `null`. The runtime registers lazy loaders; unrelated scripts/check/
compile must not evaluate the adapter or engine. The adapter is pure Lua with
no Fennel/repl dependency; Rust adds help metadata to actual exported functions
when required in Fino. No printing, file I/O, host exit or automatic JSON CLI.

Use from a script, task body or the REPL:

```fennel
(local json (require :fino.json))
(local (text failure)
  (json.encode {:name :build :items (json.array []) :value json.null}))
(assert text (and failure failure.message))
(local (value decode-error) (json.decode text))
(assert (not decode-error))
(= value.value json.null)
```

`encode(value)` and `decode(text)` return exactly `result, nil` or `nil, failure`.
Failure is plain `{kind="encode"|"decode", message=...}` without retained input
values or a fabricated source span. Successful false and null remain values.
Use local bindings for composition: Lua forwards all results of a final call
argument, so `decode(assert(encode(value)))` supplies both text and nil. Bind the
encoded text first (or parenthesize the inner expression to select one value).
Bad function arity or decode input type raises a clear API error; unsupported
data returns failure. Unexpected engine error objects and typed interruption
must propagate unchanged, rather than becoming ordinary JSON failures.

`array(values?)` and `object(values?)` return one shallow copied table; absent
values means an empty container. Invalid table/key declarations raise before
encoding. They do not mutate or recursively convert caller values. Encoding
takes a raw validated deep snapshot so user getters, iteration/length/equality/
encoding metamethods are not invoked. These are boundary copies, not a new
immutable language collection or project schema system.

## Value policies

- **Null/missing:** `json.null` is an identity sentinel for the loaded module.
  All decoded nulls use it, including at the document root and inside arrays.
  Lua nil means absent; encode(nil) fails, and object fields set to nil disappear
  through ordinary Lua assignment. Use the sentinel explicitly. Normal require
  caching preserves its identity; replacing/reloading the module creates a new
  sentinel rather than rewriting existing values.
- **Arrays/objects:** decoded values are ordinary tables without metatables or
  public length fields. The adapter keeps empty-array kind in a weak-key identity
  map, translating Lunajson's internal `[0]=length` representation at the boundary.
  ipairs/# and table.insert/remove work normally, including filling/clearing an
  empty array. Encoding accepts dense positive-index arrays or string-keyed
  objects. Empty unmarked tables mean object, so empty Fennel [] needs
  json.array([]) when [] is intended. Reject holes, mixed keys, nonpositive/
  fractional numeric keys and metatables. Never truncate data after a hole or
  discard fields attached to an array. Null elements must be explicit. A plain
  table copy or module reload does not carry the private empty-array identity;
  rewrap with json.array when needed. Existing values are not mutated on reload.
- **Strings:** require valid UTF-8 in document text, object keys and string
  values, using the standard utf8 library available in the qualified Lua hosts.
  Preserve embedded NUL/control characters as escaped JSON and Unicode surrogate
  pairs through upstream decoding. No Unicode normalization or replacement of
  invalid bytes. The public adapter targets qualified Lua 5.4/5.5, not every
  older Lua version supported by the raw engine.
- **Numbers:** finite Lua numbers only; reject NaN/infinities and integral values
  outside +/-9007199254740991 in the encoded/decoded values. Fractions retain normal floating
  approximation and very small numbers may underflow. This bounds common
  cross-language integer precision; it is not arbitrary-precision or lexically
  lossless JSON. Represent larger identifiers/integers as strings. Preserve
  ordinary Lua numeric values outside the explicit JSON boundary.
- **Numeric locale:** require dot-decimal numeric formatting (for example C),
  which is Fino's normal startup behavior. A separate-process qualification found
  that this pinned upstream decoder raises a replacement-string error under an
  available comma-decimal locale. The adapter returns a clear encode/decode
  failure before engine construction in that context; it never changes the host
  process's locale. Do not claim all numeric locales work. Locale tests run only
  in external processes, avoiding global-locale races between Rust test VMs.
- **Decode grammar:** one complete document with only JSON whitespace around it.
  Reject trailing documents/garbage, comments, BOM, invalid escapes/surrogates,
  leading-zero numbers and trailing commas through the upstream decoder. Duplicate
  object keys use the last value; no duplicate-key detector or custom tokenizer.
- **Errors/limits:** cycles and unsupported values (functions, threads, userdata)
  fail without callbacks. Shared acyclic subtrees are copied, with no identity
  round-trip promise. Bound adapter traversal to 128 container levels and input/
  output to 16 MiB. Output length is checked after encoding; raw decoder recursion
  is bounded separately by upstream at 1000. These whole-document operations can
  allocate intermediate data; they are not a streaming parser or resource sandbox.
- **Output:** compact valid JSON, no automatic newline/output, and unspecified
  object key order. Do not promise stable textual ordering or canonical JSON.

## Delivery and verification

The runtime embeds lazy `fino.json` plus private
`fino._lunajson_decoder`/`fino._lunajson_encoder` factories. Fresh engine contexts
per operation avoid retaining the last parsed input in a module-global decoder.
Keep the package notice alongside copied Fino binaries. For ordinary Lua, carry
`fino/json.lua`, `fino/_lunajson_decoder.lua`, `fino/_lunajson_encoder.lua`, the
upstream MIT license/README/changelog and pin manifest. Compilation does not
discover or bundle those files. No external package installation is needed.

From the checkout, the ordinary example module is also a script/task consumer:

```sh
./target/debug/fino --no-init --no-history -i examples/json/inspect.fnl '{"items":[null,{},[],false]}'
./target/debug/fino --no-init --no-history --project examples/json -i --task decode '{"items":[null,{},[],false]}'
```

Both return the same kind of workspace, without printing a document. Try
`(i workspace.value)`, `(h workspace.encode)`, `(workspace.encode)` and edit
`workspace.value` before encoding again. Helpers are separate from the data.
`tests/json_pty.py` compiles the consumer, copies the exact adapter/factories/
notices, removes its Fennel sources and runs the relocated tree in ordinary Lua
with an explicit LUA_PATH. That qualification uses an installed ordinary Lua;
running Fino itself requires no companion Lua executable.

Qualify raw factory behavior before adapter integration, including strict
malformed/trailing input, null/empty containers, numeric and UTF-8 limits and
unsafe sparse/mixed encoder defaults. Then exercise the public corpus in scripts,
static-metadata tasks, a real REPL, embedding and relocated ordinary Lua, plus
actual typed interruption/metadata/lazy-loading checks. Keep check/compile and
compile-time macro loading separate. Run the fresh full gate before C2 acceptance.
The separate [C3 report consumer](report-json.md) adds explicit --format json;
its acceptance is recorded independently from this library's C2 checkpoint.
