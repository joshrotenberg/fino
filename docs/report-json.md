# Whole-report JSON — C3 contract

Status, November 5: C3 complete. Fresh full gate passed 140 Rust tests, 30 PTY
suites, two qualification probes and strict Rust checks, including copied-release
and relocated ordinary-Lua JSON delivery. Evidence and limitations are in
[progress.md](progress.md). Reuse fino.cli and the qualified fino.json library.
No new serializer, stream mode or task grammar.

## Data and live values

Emit one compact document plus one newline:

```json
{"files":[{"file":"notes.txt","bytes":8,"lines":1,"words":2}],"totals":{"bytes":8,"lines":1,"words":2}}
```

Object key order is unspecified. Files remain ordered, including duplicates;
even a one-file report uses this shape. JSON escapes labels without changing
their bytes/Unicode meaning. No file contents, helper functions, host handles,
human TOTAL label or extra user-attached fields are serialized.

Add two ordinary documented workspace functions alongside existing helpers:

- `data()` copies current rows and current totals into fresh plain tables. The
  snapshot is detached from later edits. It neither refreshes totals nor reads
  files. Required labels/counts must be strings/numbers and files a dense array;
  shape mistakes raise before output. Read raw fields/keys without data getters.
- `json()` takes a fresh data snapshot and returns fino.json's text,nil or
  nil,failure without printing. Lazily require JSON only here; tag the copied
  files array explicitly so clearing the live rows produces [] rather than {}.
  JSON's UTF-8/number/locale/resource limits apply. Data-shape errors still raise.

Rows and totals stay independently editable. Editing rows without refresh can
leave totals inconsistent by choice; serialization reflects the current values
rather than silently recomputing them. The actual report workspace is still the
script's single return, so -i/embedding retain its identity and helpers. Library
imports, text formatting and data() need no JSON initialization or output.

## Entry options and output ownership

Declare long string option --format FORMAT; allow text (default) and json.
Support existing --format=json and --format json parser forms. Reject invalid/
empty choices, duplicates and missing values before report loading/input reads,
including invalid choices alongside --help. Successful help requires no files,
report or JSON module, returns zero values, and retains its existing print path.
The ordinary summary.report and positional report task do not parse CLI options.

For data output in both modes: read all files, format/encode the complete report,
then explicitly write text plus newline to Lua's io.stdout and flush it. Check
both return values; a detected write/flush failure raises a useful error/status 1
with best-effort existing stderr diagnostics and no successful -i handoff. Closed
readers are failures for data; do not apply informational CLI EPIPE success.
Already-written bytes/read effects remain; never retry or replay output.

This intentionally tightens the report entry's former unchecked print behavior
for data-output errors. Normal text bytes stay the same. Native Lua stdout goes
to the host OS descriptor, bypassing Fino's Output router/pager; embedding hosts
retain that existing native-I/O distinction. Core print, background output,
compiler output, static CLI help and positional task output are unchanged.

## Delivery and acceptance

Compile entry/report modules explicitly. For ordinary Lua, carry both CLI and
JSON adapters/engines and their complete notices/provenance tree. No implicit
bundling. Help/text remain usable without loading JSON; JSON mode requires the
selected library. Test actual shell pipelines and an independent JSON reader,
closed and early-exit readers, non-pipe failures and checked flush behavior.
Input/encoding failures before writes leave stdout empty.

Verify paths/labels with spaces/Unicode/quotes/newlines, input order/duplicates,
binary file counts, argument failures before effects, inert imports/help, live
mutation/detached snapshots/identity/metadata in -i and embedding, and complete
source-free ordinary-Lua relocation. Run the fresh full gate before accepting C3.
JSONL, streaming/default changes and new task/config loaders remain out of scope.
