# Bounded TOML diagnostics — AR3

AR3 addresses audit A3 for the existing `fino.toml` codec. This is the selected
contract and source scope. The `bounded-errors-5` implementation applies the
selected source/message/path limits. Fresh cross-host regressions, exact
provenance reconstruction and the full ROADMAP gate passed. Review disposition
and acceptance evidence are recorded in progress.

## Existing ownership and source evidence

The immutable Tinytoml revision is
`5517aa5d398ae0c992799decc460ec253a62552a`. Its original Lua SHA-256 is
`0a0ad7edaac6b95f4da4c3312a24465390367dfeb68c57776fd70334b0f97858`.
The design baseline derived source declared `adapter-errors-4`. The implementation
declares `bounded-errors-5`.
[Its manifest](../vendor/tinytoml/compat/manifest.json) records source/patch hashes. The cumulative
`numeric-errors.patch`, generated Lua and hashes remain the reproducible delivery
relationship checked by [toml_compat.py](../scripts/toml_compat.py).

At the design baseline `3ad3826`, `_error` at derived lines 237–268 searches with
the unanchored `.-\n` pattern, copies the whole line and appends the supplied
message. Several callers have already copied whole input-derived values into
that message. There are 53 `_error` call sites. Relevant paths are as follows.

| Source in vendor/tinytoml/compat/tinytoml.lua | Diagnostic work |
| --- | --- |
| `_error`, lines 237–268 | Source-line search/copy, filename, line header, message, optional specification link and private failure callback |
| Escape errors, lines 415, 429 and 475–476 | Escape text, including a diagnostic-only unanchored search for a non-quote byte |
| `close_bare_string`, line 600 | Full invalid-token substring solely for its message |
| Numeric validation, lines 607–719 | Token strings and, in some errors, concatenated `sm.match`/`sm.ext` |
| Unknown value, line 912 | Full rejected value in the message |
| Table/key conflicts, lines 996–1091 | `sm.tables[i]`, `sm.value`, `sm.keys[i]`/last key and `tostring(sm.value)`. Four full path joins, one `sm.tables` and three `sm.keys` |
| `error_invalid_state`, lines 1100–1111 | Fixed prose plus one input byte |
| UTF-8 validation failure, lines 1389–1393 | Real line/start metadata with the parser cursor still initialized to 1 |
| lua/fino/toml.lua, `attempt` | One private marker separates expected returned failures from original unexpected thrown values |

The TOML engine renders a source line and prose. Its formatter emits no caret.
Public decode failures contain `kind`, `message` and an optional upstream `line`.
`sm.i` can point after a rejected token or remain 1 during UTF-8 validation, so it
does not establish an offending-byte column. Retain the existing line-only TOML
location contract. Fino's outer diagnostic carets describe Lua/Fennel call sites
and retain their existing owner. The TOML-input caret budget for this slice is 0.

## Selected text budgets

Use private constants in the derived engine. Budgets count Lua string bytes.

| Component | Retained input budget | Omission rule |
| --- | --- | --- |
| Source line | First 160 bytes of that actual line | Append ASCII `...` when source content is omitted |
| Individual token/key/value fragment | First 80 bytes | Append `...` when omitted |
| Joined diagnostic key path | First 80 bytes including dots | Stop traversal at the budget and append `...` when omitted |
| Filename in `_error` header | First 160 bytes | Append `...` when omitted |
| Prose message passed through `_error` | First 1024 bytes | Append `...` when omitted |
| Optional specification anchor | First 80 bytes | Existing literal anchors fit completely |
| Assembled engine diagnostic payload | At most 4096 bytes | Enforce through bounded components and test the complete payload |

For valid UTF-8 text, prefix clipping ends at a complete code point at or before
the byte budget. It examines only the small boundary neighborhood. Raw-engine
invalid UTF-8 rejection keeps its existing byte-oriented diagnostic treatment.
The public adapter already rejects invalid UTF-8 before calling the parser.
An existing one-byte echo can itself be a partial UTF-8 sequence even when input
is valid. In particular, the escape locator ends at the first non-quote byte,
which can be the lead byte of `é`. Retain those existing fragment bytes. The
code-point boundary rule governs clipping a valid fragment, with existing
byte-oriented fragments kept byte-oriented. Include immediate and quote-prefixed
non-ASCII escape cases in the baseline comparison.

Retain the existing source control-byte escaping, applied after clipping. Its
maximum expansion is four output bytes per retained source byte. Keep the actual
line number, header structure, normal blank lines, error explanation and existing
specification link. Short diagnostic text keeps its current spelling and layout.
The suffix explicitly identifies omitted context. The excerpt is a prefix of the
reported line, with its original line number even when the error is farther along.

Source content excludes LF and includes a preceding CR. CR counts toward the 160
raw-byte budget and retains the existing `\x0d` rendering when included. Thus 159
ordinary bytes followed by CRLF fit completely. 160 ordinary bytes followed by
CRLF omit the CR and receive `...`. Pin 159/160/161-byte bodies for LF, CRLF and EOF.
The selected filename-bearing rendering template is

```lua
"\n\nIn '" .. FILENAME .. "', line " .. LINE .. ":\n\n  " ..
LINE .. " | " .. ESCAPED_PREFIX .. SUFFIX .. "\n\n" .. PROSE .. "\n" .. OPTIONAL_LINK
```

SUFFIX is empty or `"..."`. OPTIONAL_LINK is empty or the existing leading-newline
specification link. The suffix precedes the two line feeds for both clipped and
complete excerpts. An exact 160-byte LF/EOF line
has an empty suffix. A final prose cap may cut quotation punctuation or an earlier
omission suffix, with a new trailing `...` identifying the omitted remainder.

The 4096-byte bound applies to the payload delivered to the private failure
callback and to public `failure.message` for parser `_error` failures. Raw Lua
`error` can add its host source prefix. Fino's outer rendering/stack context has
separate ownership. Existing private file/option assertions before parsing also
keep their own boundary. This contract concerns syntax-error construction.
Public string decoding uses the fixed filename `string input`. The filename
budget applies to private file-mode headers. Private temporal errors without a
filename keep their message-only layout and absent line metadata.

## Bounded construction inside the engine

Read at most 162 bytes beginning at `sm.line_number_char_index` and search that
bounded window for `"\n"` with the plain search flag. The extra bytes distinguish
an exact 160-byte line from omitted content and its newline. Preserve the current
CR treatment and normal blank-line layout. Keep source slicing, escaping and
concatenation within the selected budgets even for a line with no newline.
Omission means that the content before LF exceeds 160 bytes, or that a window
without LF contains more than 160 bytes. A visible LF after exactly 160 content
bytes leaves an empty suffix. The 162-byte window includes an extra lookahead
byte beyond the minimum required by this predicate.

Each input-derived fragment must be bounded before diagnostic concatenation.
Replace the diagnostic-only full substring in `close_bare_string`, full numeric
and value echoes, and full key-path joins at their callers. A bounded key-path
formatter counts separators and stops when its byte budget is consumed, including
paths of empty quoted keys. Ordinary parser token extraction and successful value
construction keep their current algorithms.

Two diagnostic locators need explicit semantics. The bare-key character class
`[^ #\r\n,]` includes tab. Find its first matching byte with a single linear
character-class search, then find/copy the retained token prefix in a bounded
window with one byte of lookahead. The invalid-escape locator currently uses
`(.-[^'"])`. Replace its repeated-start search with a single linear search for
the first non-quote byte, then copy at most the retained prefix from the original
start through that endpoint. These searches can inspect the remaining input once.
They preserve which byte terminates discovery while bounding copied text.

Preserve the existing no-match exception paths. Comma-only bare keys currently
reach a native substring argument error, and an invalid escape followed solely by
quotes can reach a nil-concatenation error before `_error`. A bounded window alone
cannot establish no match in the full suffix. Retain these original native
failure operations and unexpected-error propagation when the linear locator finds
none. These cases remain thrown errors through the adapter. Ordinary expected
syntax failures still use the callback. Cover both matches beyond the first 80
bytes and genuine no-match cases, including quote-only escape tails and EOF
immediately after backslash. Native error tests compare thrown shape and operation
text, accepting the normal source-prefix line changes caused by derived edits.

Cap the already bounded prose again at `_error` before assembling the final
payload. Bound the filename and optional anchor there as well. The complete
payload bound must hold for all 53 current error call sites and for the private
temporal validation use of `_error` without a filename. Callback invocation and
the eventual raw `error(message_text)` keep their existing order.

The selected construction has fixed retained-string/path-traversal budgets.
The two locator error branches can each perform one linear suffix search. Other
diagnostic construction uses fixed windows. This removes diagnostic-only
repeated-start searches and full-token/path copies. Parsing and UTF-8 validation still inspect input
under their existing 16 MiB public limit. Tokens and caller inputs may already
exist in memory. Trusted overridden Lua functions/private conversion callbacks
retain their normal execution ownership. These budgets concern added diagnostic
work and retained text, with usual Lua garbage-collection timing.

## Errors, API and cancellation

Keep exactly two public decode returns, `value,nil` or `nil,failure`. Real
upstream line metadata remains optional. The returned failure retains its usual
plain mutable fields. Its message is a bounded copy, with caller input ownership
remaining ordinary Lua string ownership.

The private engine failure callback is called once with the assembled payload
and the same available line. The adapter continues using its fresh private marker
and exact marker comparison. Unexpected objects, strings, false/nil errors and
actual native Interrupted propagate through existing protection boundaries.
Earlier effects and later independent-call recovery retain their contracts.

Capture or call ordinary string primitives consistently with the current engine.
Formatting failures must propagate their actual error value. String matching on
error messages, retry, replacement error objects and interruption registries have
no role in this change. Preserve existing numeric/container/temporal/string,
locale, input/depth limits and lazy module behavior from [the codec contract](toml.md).

## Implementation and acceptance sequence

1. Implement the narrow cumulative derived patch and generated snapshot/hash
   update. Retain the six original source/license/provenance files exactly and
   reconstruct using the existing script. Document the compatibility revision.
2. Add real engine/adapter regressions for long lines with and without newline,
   early/late errors, exact budget edges, CRLF, tabs/control escaping, Unicode
   clipping, long rejected tokens, repeated keys and deep/empty-key paths.
   Include all four path joins, escape echoes, filename-free temporal errors and
   the two locator no-match exceptions. Check the component maxima as well as
   the overall 4096-byte bound.
   Exercise filename budgets through private file-mode parse. For defensive
   prose limits beyond reachable current messages, use private helper evidence
   or an explicit source-bound calculation and record that coverage distinctly.
   Check bounded public payloads, real line data, omission markers and ordinary
   short diagnostic layout against the current baseline.
3. Run copied derived source/adapter in Fino Lua 5.4 and ordinary Lua 5.5 with
   ambient/native/source-checkout lookup excluded. Measure bytes copied/returned
   for diagnostic slices, escaping and joins, alongside bounded path traversal.
   Permit the two explicitly linear locator scans over the remaining input and
   check their scan counts separately. Include multi-MiB comma-only and quote-only
   no-match tails under external timeouts. Timings are observations,
   while external timeouts catch the former no-newline stall. Include large
   malformed inputs near the existing 16 MiB public limit.
4. Use actual embedding interruption and unexpected-error fixtures in the
   diagnostic path, preserving original values, prior effects and fresh recovery.
   Re-run the existing numeric/kind/resource/API and consumer/delivery suites.
5. Verify the complete source/license/patch/manifest delivery relationship and
   the fresh full ROADMAP gate plus new applicable suites. Claude kit review is
   required before each merge. Only then accept AR3 and advance to AR4.

AR3-A is this contract/source scope. AR3-B implements the first coherent engine
and error-boundary slice. Acceptance/delivery may span later reviewable chunks.
The completed CLI signal/output work remains the inherited runtime baseline.

## Implemented evidence

The shared actual-engine corpus covers all four path-conflict callers, short
layout, byte/CRLF/control/Unicode boundaries, marker aliases and legacy no-match
exceptions. Rust embedding checks retain actual typed Interrupted values through
four formatting phases and recover in a fresh same-sized decode. Both relocated
Lua hosts exercise near16 MiB malformed input and multi-MiB locator failures, with
ambient/native/init lookup excluded and complete Tinytoml evidence copied.

Private helper coverage loads exact helper source bytes separately to exercise
the defensive prose cap and bounded traversal proxy. Public engine execution
remains a separate part of the same process suite. Existing TOML consumer,
compiled/copied delivery and all other ROADMAP suites passed in the fresh gate.
The detailed receipts, failures and read-only Claude coverage are in progress.
