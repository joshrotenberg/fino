# Optional Finocchio compatibility example

This is a local qualification of a portable library, not a bundled Fino standard
library, package manager or new language feature. The unchanged export lives in
`examples/schema/package`: revision `bb0f0441dcf58481c813bef2e3df6ddb4264726d`,
manifest SHA256 `6006c81ae79b71504787702c490b97b4f909c41176ee75112db133760fd3f4b5`.
The [upstream API snapshot](../examples/schema/package/UPSTREAM-GUIDE.md) and
[package guide](../examples/schema/package/README.md) specify the library contract.
MIT/Apache-2.0 notices and the build compiler's license accompany the export.
No upstream checkout, Lua package installation or network access is needed to
run this example. Fino itself does not load this dependency unless requested.

## Prepare an explicit module tree

After `cargo build --offline --locked`, from the project root:

```sh
python3 examples/schema/prepare.py --out target/schema-source
./target/debug/fino target/schema-source/run.fnl good
./target/debug/fino --no-init --no-history -i target/schema-source/run.fnl
```

Preparation verifies the pinned manifest, exact file set and all package hashes,
then copies the sources and consumer into one ordinary module tree. Existing
destinations are rejected, including incomplete earlier results; use a fresh path.
No global module paths or initialization files are changed. `prepared.json`
records the selected mode, dependency pin and composed file hashes;
`dependency-manifest.json` describes the original export, not the composed tree.
Prepared inputs are trusted local code, and compilation can execute macros.
Content hashes are provenance/integrity evidence, not signatures or a sandbox.

`good` prints `returned=2`: the wrapped service returns integer `2` and an
explicit nil. Its schema describes a configuration record plus an application
lookup callback; that callback must also return an integer and a nil. The
workspace records implementation and callback effects for observation.

At the REPL:

```fennel
(h workspace.run)
(i workspace.schemas.Config)
(workspace.schema.form workspace.schemas.Lookup)
(local bad (workspace.try :bad-callback))
(i bad.report {:depth 8})
(print (workspace.error-text bad.report))
workspace.effects
(= bad workspace.last)
(local empty (workspace.try :none))
empty.values.n ; 0
(local explicit-nil (workspace.try :nil))
explicit-nil.values.n ; 1, despite the missing table slot
```

Tab completes the workspace/module table members. An explicit optional adapter
documents `workspace.run` and registers an inspector for this example's three
known opaque schema handles. It calls the public `schema.form` API only when
inspection is requested, never during completion. Inspection neither invokes
the wrapped function/callback nor validates configuration. The adapter exports
no global names. Requiring the portable schema library does not install it.

The example's entry installs that adapter when the host exposes `repl`; ordinary
Lua skips it. The portable `schema_workspace` module has no host APIs or I/O at
import. Constructing a workspace prepares explicit schemas but runs no callbacks.
Opaque schema handles remain native tables backed by private library state;
ordinary table inspection alone cannot describe their definitions.

## Error data, display and effects

`workspace.capture function ...` explicitly calls a function and returns either
`{ok=true, values=packed}` or `{ok=false, report=original_error}`. Successful
`values.n` retains exact arity, including zero results, nil slots and trailing
nils. A caught error object is retained by identity, without forced stringification;
nil errors retain `ok=false` with a nil report. Arbitrary successful values are
also kept by reference. Capture does not copy data, restore mutations or retry.

`workspace.error-text report` uses the upstream optional diagnostic formatter
with config/lookup labels. It returns readable text for recognized schema
reports and nil for unrecognized errors; consumers must decide their fallback.
The report remains independently inspectable. For example:

```text
contract violation: application at lookup.returns (provider)
  lookup.returns[2]: expected-nil (expected nil)
```

The CLI explicitly converts a failed captured report to that text and raises a
normal error, producing status 1 and stderr diagnostics without success stdout.
The shown source location is the explicit presentation/rethrow site, not the
field's origin. Schema data paths are not Fennel source spans. The CLI entry
therefore does not return the failed report; use `workspace.try`/`capture` at the
REPL to retain it. General uncaught errors still follow the existing core path:
short schema `tostring` text and normal source/stack diagnostics. No global error
handler, new diagnostic protocol or automatic retained-error history was added.

Available fixtures:

| Argument | Outcome |
| --- | --- |
| `good` | Two results: integer and explicit nil; implementation and callback each run once |
| `none`, `nil` | Successful capture of zero results versus one nil |
| `invalid` | Data validation report with field paths |
| `bad-config` | Invalid input before implementation or callback effects |
| `bad-callback` | Callback's second result violates nil schema; prior effects remain |
| `one-result`, `extra-nil` | Exact callback arity mismatch: expected 2, actual 1 or 3 |
| `limit` | Incomplete validation via a logical work budget, without value-invalid status or blame |

For example, `./target/debug/fino target/schema-source/run.fnl limit` exits 1
with `validation incomplete`. Logical work/depth/problem limits are distinct
from timeouts, native memory limits or sandboxing. Schema validation is
point-in-time; it neither freezes mutable tables nor inserts defaults/coercions.
Argument checks precede implementation effects, while result checks follow them.

## Emitted Lua and relocation

```sh
python3 examples/schema/prepare.py --mode lua --out target/schema-lua
./target/debug/fino target/schema-lua/run.lua good
./target/debug/fino --no-init --no-history -i target/schema-lua/run.lua
```

Lua mode copies the dependency's already exported Lua bytes unchanged and compiles
only the three local consumer/adapter files with Fino. It does not need Fennel
sources at runtime. The complete prepared tree can move to another directory;
Fino finds its modules beside the entry independently of cwd. Ordinary Lua can
run `run.lua` with `LUA_PATH` set to `/absolute/prepared/tree/?.lua;;`; it skips the
Fino-only inspection adapter. Source-mode library functions have source metadata;
the emitted library does not acquire docstrings just because it is loaded by Fino.

`python3 tests/schema_pty.py` verifies both prepared modes, CLI exits/output,
source-free dependency bytes, relocation, exact return/error identity, effects,
limits, live completion/help/inspection and recovery after an uncaught contract
failure. It rejects a tampered dependency before creating a destination. It also
runs the compiled entry in ordinary Lua when installed. This is host compatibility
evidence, not a rerun of Finocchio's complete conformance suite.

## Decision from this slice

The pinned pure-Fennel/emitted-Lua package works in Fino's existing Lua 5.4 host.
Keep it optional. Explicit capture plus the library's formatter is sufficient
for this example; postpone a general structured-error registration protocol until
another consumer needs it. Public schema forms and deliberate metadata attachments
provide useful inspection/help without compiler changes or a mandatory type
system. Project dependency preparation remains explicit; no configuration schema,
registry resolver, native loading or agent API follows from this experiment.

The next bounded design step is project/task discovery: use the reporting tool
and this prepared dependency tree to specify module paths, executable startup
versus data configuration, metadata and one serial task invocation. Design that
surface before implementing dispatch or auto-loading executable project files.
