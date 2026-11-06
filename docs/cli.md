# Script arguments and help — C1 contract

Status, October 23: contract, upstream qualification, public adapter, lazy Runtime
loaders and report help/delivery integration are complete. The fresh full gate
passed: 127 Rust tests, 27 PTY suites, parser probe, strict Clippy, formatting,
all-target build and rustdoc; [progress.md](progress.md) records evidence.
The separate T1/C2/C3 queue is also complete: ordinary project tasks, a pinned
[JSON library](json.md) and [explicit JSON reporting](report-json.md). Those
acceptance results are independent of this October 23 C1 checkpoint.

## Choice: reuse a parser behind a small ordinary module

Select unchanged luarocks/argparse 0.7.2 at commit
`a5ab54f8161f9f508b058411f64c2c72d974733b`, under its MIT license.
The qualification copy in [vendor/argparse](../vendor/argparse/manifest.json)
retains source, license and README, with SHA-256 content hashes and the upstream
source Git blob checked by the offline probe. Runtime installs lazy loaders:
neither adapter nor engine is evaluated until required. The reporting entry uses
the adapter before loading report code or reading files.

Primary references: [pinned source](https://github.com/luarocks/argparse/blob/a5ab54f8161f9f508b058411f64c2c72d974733b/src/argparse.lua),
[license](https://github.com/luarocks/argparse/blob/a5ab54f8161f9f508b058411f64c2c72d974733b/LICENSE),
[parser/error/help documentation](https://argparse.readthedocs.io/en/stable/parsers.html)
and [option/duplicate behavior](https://argparse.readthedocs.io/en/stable/misc.html).
The stable tutorial describes 0.7.1; the observed/pinned source reports 0.7.2.
Qualification below tests the pinned bytes instead of inferring all behavior
from that older tutorial.

| Choice | Fit | Cost / boundary |
| --- | --- | --- |
| Focused Lua/Fennel tokenizer/help module | Can implement just booleans, strings and operands with no dependency | Fino would own tokenization, aliases, missing/attached values, duplicates, usage formatting and their future fixes. No such module exists in the current tree; no speculative implementation/size claim was measured. |
| Unchanged argparse plus a small adapter — selected | Existing tokenization/help, pure Lua, MIT, portable source delivery; actual required forms pass in this host | 57,956 source bytes / 2,100 source lines, plus an adapter and pinned dependency maintenance. Its raw public object is unsuitable as Fino's embedding API. |

This chooses ecosystem reuse for the parsing engine, not its entire command or
callback API. The adapter hides the mutable upstream builder, accepts a
bounded data declaration and returns ordinary values. No parser fork, global
patch to os.exit/print, installation, native module, completion generator or
subcommand DSL is selected.

## Why the adapter is required

The real Fino Lua 5.4 probe observed:

- Default `:parse` prints diagnostics and exits 1 on an unknown option.
- Default help prints and exits 0 **even through `:pparse`**; execution after the
  call was not reached. `pparse` alone does not make that help action embeddable.
- Disabling automatic help with `add_help(false)`, declaring help as an ordinary
  boolean flag, using only `pparse(explicit_argv)` and rendering `get_help()`
  returned values/text without print, exit, require or file-open calls.
- `overwrite(false)` rejects repeated options; the selected short/long aliases,
  attached string values, --, interspersed options, Unicode and empty values work.
- Raw upstream parsing silently truncates a sparse argv at a hole. The adapter
  must validate and snapshot input before handing it to upstream code.
- `pparse`'s unexpected-error handler does not preserve an arbitrary error table
  by identity, and uses debug.traceback. The selected bridge sketch instead uses
  pcall around this pin's `_parse` with a private expected-error sentinel; it
  returns expected argument messages and rethrows unexpected objects unchanged.
  The probe verified exact table identity and all selected token forms through
  that bridge. This intentionally depends on a pinned private entry point;
  dependency upgrades must requalify it. No upstream source patch is made.

Probe effects were guarded only inside the test process and restored afterward;
production code must not change global I/O/exit functions. The relocated safe
configuration also passed with the locally installed ordinary Lua 5.5.1.
Fino's vendored 5.4 execution is the selected host evidence; no claim of an
external Lua 5.4 installation, all Lua versions, or upstream Busted conformance.
The bridge does not require a debug library. Adapter-level Rust regressions now
also exercise a real InterruptHandle request while inside the engine, typed
Interrupted propagation and a successful next evaluation. Only the selected
declarations/token forms were qualified, not the entire upstream feature set.

Run offline, after building Fino:

```sh
python3 tests/cli_design_probe.py
```

## Implemented adapter API

Use ordinary `require("fino.cli")` with two functions:

```lua
local cli = require("fino.cli")
local spec = {
  name = "summarize.fnl",
  description = "Report explicit files.",
  operand = "FILE",
  options = {
    {name="help", short="h", kind="flag", description="Show help."},
  },
}
local result, failure = cli.parse(spec, arg)
local text = cli.help(spec)
```

This API is available in Runtime and used by the reporting entry for help.

- `parse(spec, argv)` returns exactly `result, nil` or `nil, failure` for argument
  parsing. Result has `options` and dense ordered `arguments`; absent flags are
  false, absent string options are nil. Failure has `kind="argument"` and a
  diagnostic `message`; it carries no partially usable parse. It prints/exits
  nowhere. Caller chooses presentation, domain validation and exit behavior.
- `help(spec)` returns help text and performs no parsing/file/process I/O. No
  implicit help option or side-effecting action is inserted; callers declare it.
  Both functions validate declarations before constructing an upstream parser.
- Invalid declarations or malformed argv tables raise a clear API error before
  parsing/effects. Read raw entries without __pairs/__index/__len/__tostring.
  Snapshot dense positive-index string argv; preserve bytes/empty strings and
  input order/duplicates. Ignore integer keys <=0 (ordinary Lua interpreter/script
  metadata); optional `n` must equal the positive token count. Reject holes,
  non-string tokens, inconsistent n and other keys. Do not mutate arg/spec.
- Spec fields are name (required nonempty string), description (optional string),
  operand (optional display label, default ARG), and options (optional dense
  declarations, default empty).
  Each option has name, optional short, kind, optional description/metavar.
  Long names match `[a-z][a-z0-9-]*`, short names are one ASCII letter, and all
  names/aliases must be unique. kind is flag or string; only string options have
  metavar. Reject unknown keys, conversion/action callbacks and arbitrary objects.
  No defaults/coercion/required-option mechanism is needed in this first slice.
- Build fresh private upstream parser state per call, disable automatic help,
  allow zero-or-more operands, and reject repeat occurrences through either
  alias. Use the identity-preserving bridge to the pinned `_parse` entry with
  explicit argv, never upstream's captured/default global arg or its pparse
  unexpected-error formatter.
  Preserve typed interruption if it escapes the engine; unexpected engine errors
  must be handled distinctly from ordinary argument failures, without host exit.

## Token and reporting rules

Support declared `-h`/`--help`, boolean short clusters, `--name VALUE`,
`--name=VALUE` and `-nVALUE` for string options. Options may appear among operands.
Unknown options/abbreviations, values attached to flags, duplicates and missing
values are errors. `--` ends option parsing. A string value beginning with - can
be supplied attached with =; do not guess that an unknown option is a value.
The token - itself is an ordinary operand. This does not make it stdin unless
the calling tool separately implements that meaning.

Parsing scans/validates the whole argv even with --help present; malformed
requests still fail. Domain operand requirements are checked by the caller after
successful parsing: the report can show help without files, otherwise requires
at least one filename. C1 originally declared only help in that entry. C3 adds
--format text|json and validates its domain choices before help or input effects.

The report's --help/-h will deliberately gain option meaning. A literal file
named --help then uses `summarize.fnl -- --help`. Ordinary positional invocation
and default text output stay unchanged; summary.report and positional project
task APIs are separate. Interpreter flags still stop at the script path. Help
returns no script results; if the caller chose -i, normal successful-script
continuation may inspect an empty result set rather than terminating the host.
No report/JSON module or input files should be loaded for help/parse failure.

## Delivery and reporting integration

The pure-Lua adapter and lazy Runtime loaders provide fino.cli and private
fino._argparse without eagerly compiling/loading them for unrelated scripts.
Descriptions attach to the actual adapter functions when loaded in Fino, with
no dependency on repl/Fennel in the ordinary-Lua module itself. The Fino engine
loader gives upstream an empty private fallback arg; the adapter captures its
private Parser class once and constructs fresh state without later global argv
reads. This is another pin-specific boundary verified by the adapter regressions.

Source-free reporting artifacts carry fino/cli.lua, fino/_argparse.lua and the
selected license/provenance alongside report modules. The executable
[reporting](reporting.md) and [quickstart](quickstart.md) recipes list those files;
--compile still does not discover or bundle them.
No new Rust dependency or global package installation is needed.

tests/cli.rs and tests/cli_pty.py cover adapter shapes/metadata/error/interruption,
real terminal/embedding handoff and relocated ordinary-Lua source delivery.
tests/report_cli.rs guards input/module/process/exit effects before help and
argument errors, zero help return arity and actual workspace identity. The report
process suite covers literal filenames, positional tasks, missing report modules,
PATH/cwd, -i/embedding and a complete source-free ordinary-Lua tree. Generated
help uses the public operand label in both usage and argument descriptions;
the private result target is hidden. Upstream source remains unchanged.
The staged quickstart tree and notice set are executable documentation. C1 is
accepted after its fresh complete gate; C2 implementation is a later chunk.
