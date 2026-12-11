# A first Fino workspace, outside the checkout

> This walkthrough is for the archived Fennel runner. For the current Luau CLI, follow the [local Luau runner rehearsal](runtime-qualification.md#installed-runner-and-relocated-apps).

This walkthrough takes you from a script to a live workspace, reusable project
tasks, an optional Lua library and compiled tools. It uses a private local copy
of Fino and explicit example files. Nothing is installed globally or published.

Current execution evidence is macOS arm64. Building needs an edition-2024 Rust
toolchain and native C build tools for vendored Lua; Python 3 prepares the optional
example. The offline commands require dependencies already in Cargo's cache.
A new machine needs an ordinary dependency fetch before an offline build can work.
Running the copied executable does not need Rust, Python, a Lua/Fennel executable
or the original checkout. It still depends on compatible host OS/system libraries;
this is not a cross-platform or statically linked release promise.

## Prepare a private demo

From the Fino checkout, in a POSIX shell:

```sh
cargo build --offline --locked --release --bin fino
export FINO_SOURCE="$PWD"
export FINO_BINARY="$FINO_SOURCE/target/release/fino"
export FINO_DEMO="$(mktemp -d "${TMPDIR:-/tmp}/fino-demo.XXXXXX")"
```

The following block stages just the binary and application files used here.
It also uses the existing pinned schema preparation recipe, including its
dependency/license hashes and receipts. Fino itself does not bundle that optional
package. Preparation rejects existing destinations; if interrupted, keep the
partial effects for inspection and choose a fresh demo directory for a new run.

<!-- fino-onboarding:stage -->
```sh
(
set -eu
test -x "$FINO_BINARY"
mkdir "$FINO_DEMO/bin" "$FINO_DEMO/examples" "$FINO_DEMO/work"
mkdir "$FINO_DEMO/examples/fino"
cp "$FINO_BINARY" "$FINO_DEMO/bin/fino"
cp "$FINO_SOURCE/vendor/FENNEL-LICENSE" "$FINO_DEMO/FENNEL-LICENSE"
cp "$FINO_SOURCE/vendor/argparse/LICENSE" "$FINO_DEMO/ARGPARSE-LICENSE"
cp "$FINO_SOURCE/vendor/lunajson/LICENSE" "$FINO_DEMO/LUNAJSON-LICENSE"
cp "$FINO_SOURCE/vendor/tinytoml/LICENSE" "$FINO_DEMO/TINYTOML-LICENSE"
cp "$FINO_SOURCE/vendor/argparse/README.md" "$FINO_DEMO/ARGPARSE-README.md"
cp "$FINO_SOURCE/vendor/argparse/manifest.json" "$FINO_DEMO/ARGPARSE-manifest.json"
cp "$FINO_SOURCE/lua/fino/cli.lua" "$FINO_DEMO/examples/fino/cli.lua"
cp "$FINO_SOURCE/vendor/argparse/argparse.lua" "$FINO_DEMO/examples/fino/_argparse.lua"
cp "$FINO_SOURCE/lua/fino/json.lua" "$FINO_DEMO/examples/fino/json.lua"
cp "$FINO_SOURCE/vendor/lunajson/decoder.lua" "$FINO_DEMO/examples/fino/_lunajson_decoder.lua"
cp "$FINO_SOURCE/vendor/lunajson/encoder.lua" "$FINO_DEMO/examples/fino/_lunajson_encoder.lua"
cp "$FINO_SOURCE/vendor/lunajson/README.md" "$FINO_DEMO/LUNAJSON-README.md"
cp "$FINO_SOURCE/vendor/lunajson/CHANGELOG.md" "$FINO_DEMO/LUNAJSON-CHANGELOG.md"
cp "$FINO_SOURCE/vendor/lunajson/manifest.json" "$FINO_DEMO/LUNAJSON-manifest.json"
cp "$FINO_SOURCE/examples/summarize.fnl" "$FINO_DEMO/examples/"
cp -R "$FINO_SOURCE/examples/report" "$FINO_DEMO/examples/report"
cp -R "$FINO_SOURCE/examples/project" "$FINO_DEMO/examples/project"
python3 "$FINO_SOURCE/examples/schema/prepare.py" --mode lua --fino "$FINO_DEMO/bin/fino" --out "$FINO_DEMO/schema"
printf 'one two\n' > "$FINO_DEMO/work/notes.txt"
cat > "$FINO_DEMO/work/hello.fnl" <<'FENNEL'
#!/usr/bin/env fino
(fn greet [name]
  "Return a greeting without printing or reading files."
  (string.format "Hello, %s!" name))
(local name (or (. arg 1) :world))
(print (greet name))
{: name : greet}
FENNEL
chmod +x "$FINO_DEMO/work/hello.fnl"
)
```

The resulting layout is:

```text
demo/
  bin/fino
  FENNEL-LICENSE
  ARGPARSE-LICENSE
  LUNAJSON-LICENSE
  TINYTOML-LICENSE
  ARGPARSE-README.md
  ARGPARSE-manifest.json
  examples/summarize.fnl
  examples/report/summary.fnl
  LUNAJSON-{README.md,CHANGELOG.md,manifest.json}
  examples/fino/{cli,_argparse,json,_lunajson_decoder,_lunajson_encoder}.lua
  examples/project/fino.toml
  examples/project/src/{tasks,build,prepare}.fnl
  schema/                 # prepared Lua modules, notices and receipts
  work/{hello.fnl,notes.txt}
```

The executable's four vendored-source notices follow the local-running inventory.
Project licensing and embedded Lua/Rust distribution review remain separate
release decisions. [Embedded-source notice inventory](local-running.md)

Only this shell's PATH is changed below. Paths, including spaces and Unicode,
remain quoted. Personal startup/history are disabled for the REPL steps so the
walkthrough does not depend on your existing configuration.

```sh
export PATH="$FINO_DEMO/bin:$PATH"
cd "$FINO_DEMO/work"
```

The remaining commands use only the staged files. `FINO_SOURCE` and
`FINO_BINARY` are no longer needed; the copied interpreter contains Fennel 1.6.1,
Lua 5.4 and its support modules. Copying it does not bundle application modules,
data files or project configuration: those are the explicit files above.

## Run a script, then keep its values

<!-- fino-onboarding:scripts -->
```sh
fino hello.fnl Ada
./hello.fnl Ada
fino -e '(print (+ 20 22))'
printf '(print (+ 20 22))\n' | fino -
fino "$FINO_DEMO/examples/summarize.fnl" notes.txt
fino "$FINO_DEMO/examples/summarize.fnl" --help
```

The greeting is `Hello, Ada!`; the two expression commands each print `42`.
The function is defined directly in `hello.fnl`. Executed Fennel scripts retain
argument lists and docstrings on their live functions, so `(h)` works after the
script returns. Reusable functions can later move into ordinary modules.
The default report is `notes.txt: 8 bytes, 1 lines, 2 words`. Add `--format json`
for one document with ordered `files` rows and `totals`; see [JSON reporting](report-json.md).
Data writes and flushes are checked, including closed downstream readers.
Script return values stay unprinted until you ask to inspect them. `-` reads a complete script from stdin;
piping input without a source selector instead uses the form-by-form REPL.
Everything after the source path is a script argument. The report entry handles
`--help`/`-h` and `--format text|json` itself, before loading its report module or
reading any files; use
`summarize.fnl -- --help` for a literal filename. Unknown/repeated options fail
before reads, even alongside help. Help returns zero values, so `-i` after a
successful help request opens the REPL with `workspace=nil`, `script-results.n=0`.

```sh
fino --no-init --no-history -i hello.fnl Ada
```

At the prompt, try Tab after `workspace.na`, then:

```fennel
(workspace.greet :Fino)       ; "Hello, Fino!"
(h workspace.greet)
(s workspace.greet)
(i workspace)
(= workspace (. script-results 1)) ; true: the actual returned table
,exit
```

The first return becomes `workspace`; `script-results.n` retains exact multiple
return arity, including nil/false. Inspection does not rerun the script.
Interactive startup happens after a successful script; script errors and
interruption exit without opening `-i`. Exit with `,exit` or EOF.

## Discover ordinary functions as tasks

<!-- fino-onboarding:projects -->
```sh
fino --project "$FINO_DEMO/examples/project" --tasks
fino --project "$FINO_DEMO/examples/project" --task-help report
fino --project "$FINO_DEMO/examples/project" --task report notes.txt
```

Listing/help read the data-only `fino.toml` without executing task modules.
Task functions can also be required and called from ordinary code. Project module
paths are manifest-relative, but the task's data path `notes.txt` remains relative
to this working directory; selecting a project does not change cwd.

```sh
fino --no-init --no-history --project "$FINO_DEMO/examples/project" -i --task report notes.txt
```

At the prompt:

```fennel
(workspace.format)
(h workspace.refresh)
(s workspace.refresh)
(local tasks (require :tasks))
(h tasks.report)
(= workspace (. script-results 1))
,exit
```

All Fino flags precede `--task NAME`. Later tokens are arguments to that function.
Tasks have no automatic retry, rollback or dependency graph; serial composition
uses ordinary calls. See [project semantics](projects.md) for discovery/overrides.

## Use an optional prepared library

<!-- fino-onboarding:schema -->
```sh
fino "$FINO_DEMO/schema/run.lua" good
```

This prints `returned=2`: the example's wrapped function returns an integer and
an explicit nil. The prepared directory includes its pinned, unchanged Finocchio
Lua dependency and the local consumer/inspection adapter; runtime needs no
original Fennel sources or preparation script. `prepared.json` describes the
composed files, while `dependency-manifest.json` describes the original export.
Hashes record content/provenance; they are not a signature or sandbox.

```sh
fino --no-init --no-history -i "$FINO_DEMO/schema/run.lua" good
```

Then `(h workspace.run)`, `(i workspace.schemas.Config)` and
`(workspace.try :bad-callback)` explore the optional library. Inspection of a
known schema uses its public form API; it does not run the callback. For error
data, effects and limits, see the [schema walkthrough](schema-compatibility.md).
The core still does not load Lua C modules or provide a general event loop.

## Check and compile a tool

<!-- fino-onboarding:compile -->
```sh
fino --check hello.fnl
mkdir "$FINO_DEMO/compiled" "$FINO_DEMO/compiled/report" "$FINO_DEMO/compiled/fino"
fino --project "$FINO_DEMO/examples/project" --task compile "$FINO_DEMO/bin/fino" "$FINO_DEMO/examples/report/summary.fnl" "$FINO_DEMO/compiled/report/summary.lua" "$FINO_DEMO/examples/summarize.fnl" "$FINO_DEMO/compiled/summarize.lua"
cp "$FINO_DEMO/examples/fino/cli.lua" "$FINO_DEMO/examples/fino/_argparse.lua" "$FINO_DEMO/compiled/fino/"
cp "$FINO_DEMO/ARGPARSE-LICENSE" "$FINO_DEMO/ARGPARSE-README.md" "$FINO_DEMO/ARGPARSE-manifest.json" "$FINO_DEMO/compiled/"
cp "$FINO_DEMO/examples/fino/json.lua" "$FINO_DEMO/examples/fino/_lunajson_decoder.lua" "$FINO_DEMO/examples/fino/_lunajson_encoder.lua" "$FINO_DEMO/compiled/fino/"
cp "$FINO_DEMO/LUNAJSON-LICENSE" "$FINO_DEMO/LUNAJSON-README.md" "$FINO_DEMO/LUNAJSON-CHANGELOG.md" "$FINO_DEMO/LUNAJSON-manifest.json" "$FINO_DEMO/compiled/"
fino "$FINO_DEMO/compiled/summarize.lua" notes.txt
```

Checking is quiet on success and does not run the script body. Fennel macro
expansion is real compile-time execution, so it can have effects; checking does
not recursively validate runtime dependencies. The compiler task prints
`Compiled 2 of 2 file(s).`; the generated entry prints the same file report.

Both Fennel modules are supplied explicitly. The pure-Lua CLI/JSON adapters, pinned
engines and notices are copied separately: compilation emits Lua, not a dependency
bundle. Fino embeds those CLI/JSON modules, but ordinary Lua needs the files above
and an explicit `LUA_PATH=/absolute/path/to/compiled/?.lua` (see
[delivery](reporting.md)). Named outputs preserve old destinations on compilation/write failure,
but a batch is not a transaction: earlier completed files remain if a later pair
fails. The compiler consumer uses argv and captured byte results through
`fino.process`; this task uses captured output. Explicit inherited output is also
available; interactive stdin and async handles remain deferred.
The [build walkthrough](build-task.md) shows live process results and failure
inspection through `-i`.

## What was verified

`tests/onboarding_pty.py` executes the marked shell blocks from this guide, then
uses real PTYs for script/task/library exploration with the copied release
executable outside the checkout. Its test environment excludes ambient Lua/native
module paths and personal startup/history. It checks the staged file set, hashes
and optional-library receipts; moves the staged directory; removes reporting
sources to exercise the emitted tree; and checks failures without a success
prompt. This is path/behavior isolation, not an OS sandbox or an assertion that
the original checkout is inaccessible to trusted code.

The fixture records executable size, platform/toolchain, shared-library observations
where available, and seven successive tiny-script launch timings after functional
checks. These are local warm-workload observations including process creation,
VM initialization and expression compilation, not a cold-start benchmark or a
performance guarantee. Exact measurements and fresh full-gate evidence live in
[progress.md](progress.md). Other OS versions/architectures, static linking,
global installation, update/distribution policy and public release remain open
P5 work; this local demo does not establish them.
