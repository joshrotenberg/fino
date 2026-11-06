# A report you can develop at the REPL

`examples/summarize.fnl` reports byte, line and word counts for explicit files.
The thin entry parses arguments through [fino.cli](cli.md), then imports
[report.summary](../examples/report/summary.fnl), reads all inputs before printing,
and returns a live workspace. The report module itself performs no I/O at import
time and uses ordinary Fennel functions with docstrings.

From the project root, after `cargo build --offline --locked`:

```sh
./target/debug/fino examples/summarize.fnl Cargo.toml .gitignore
./target/debug/fino examples/summarize.fnl --help
./target/debug/fino --no-init --no-history -i examples/summarize.fnl Cargo.toml .gitignore
```

The first command prints one line per file in input order, followed by `TOTAL`.
One file retains the original single-line output. Repeated arguments count a file
again. Missing arguments or unreadable files exit 1 with diagnostics on stderr;
even if a later file fails, no report is printed to stdout. Reads already made
are not rolled back. There is no directory discovery or stdin-data mode.

`--help`/`-h` prints generated help before loading the report module or reading
files. Options may appear among filenames. Unknown options, repeated help and
values attached to help fail on stderr before reads, including malformed requests
that also contain help. The whole argv is parsed first; successful help skips the
requirement for a filename. Use `summarize.fnl -- --help` for a literal `--help`
filename, or `--` before any other option-shaped filename. A lone `-` is a literal
filename, not stdin. Only help is declared; `--format` is not implemented yet.

Fino flags still precede the source path; subsequent options belong to this
script. `summary.report` and the project's `report` task retain their positional
filename APIs, so `--task report --help` reports a literal file, without CLI parsing.

The third command opens the REPL with the same returned table:

```fennel
workspace.bytes
(i workspace.files)
(h workspace.refresh)
(s workspace.refresh)
(workspace.describe)
(set (. workspace.files 1 :words) 7)
(workspace.refresh)
(workspace.format)
(= workspace (. script-results 1)) ; true
(local summary (require :report.summary)) ; already cached by the script
(h summary.count)
(summary.count "one two\nlast" :memory)
```

Help returns zero script values without exiting the host. If you request `-i`
with report help, the normal REPL continuation has `workspace=nil` and
`script-results.n=0`; the report module has not been loaded. The same behavior
applies through the public Rust embedding example. Parse/input failures do not
enter the success REPL.

Tab completes `workspace.` and `summary.` members. `workspace.files` is an ordinary
ordered array of row tables; top-level bytes/lines/words are editable totals.
`refresh` recomputes totals from the current rows, with no disk reads. Changing a
row does not automatically change totals; changing totals directly affects
`describe` until the next refresh. `format` prints nothing: it returns the text
for the current rows plus totals. The CLI prints that text after success.

The original one-file workspace members (`file`, `bytes`, `lines`, `words`,
`describe`) remain available, so the embedding example still works. For multiple
files, top-level `file` is `TOTAL`; individual paths live in `files`.

## Reuse without starting the command

Place a script alongside `report/summary.fnl`, then:

```fennel
(local summary (require :report.summary))
(local stats (summary.count "héllo 🙂\n" :memory))
(local report (summary.report ["notes.txt" "more.txt"]))
(print (report.format))
report
```

`summary.count text label` is pure. `summary.read filename` reads and closes one
file without printing. `summary.report filenames` reads a nonempty dense list of
filenames and returns the workspace. This is an example module, not a global
bundled `report` library or a general argument-validation API. Importing the
module doesn't depend on `arg`, execute the entry or read the input files.

Fino resolves imports beside the script, independently of cwd. Data-file paths
remain relative to cwd. The automatic module root ends after the script returns;
loaded dependencies stay cached. Successful reporting loads its CLI and report
dependencies before returning, so helpers need no late filesystem module lookup.

Counts retain the original byte-oriented semantics: Lua `%S+` word runs, newline
counts plus a nonempty final line without newline, and byte length rather than
Unicode character count. CRLF is one line; empty files have zero lines. Reads
hold each complete file in memory, then retain only its counts. Use small files;
streaming, locale-aware tokenization and arbitrary-size counters are not promised.
This is a human text report, not a format for parsing arbitrary path strings.

## Compile and relocate the module tree

Compile the entry and module separately; compilation does not bundle requires:

```sh
mkdir -p target/report-example/report target/report-example/fino
./target/debug/fino --check examples/summarize.fnl
./target/debug/fino --check examples/report/summary.fnl
./target/debug/fino --compile -o target/report-example/summarize.lua examples/summarize.fnl
./target/debug/fino --compile -o target/report-example/report/summary.lua examples/report/summary.fnl
cp lua/fino/cli.lua target/report-example/fino/cli.lua
cp vendor/argparse/argparse.lua target/report-example/fino/_argparse.lua
cp vendor/argparse/LICENSE target/report-example/ARGPARSE-LICENSE
cp vendor/argparse/README.md target/report-example/ARGPARSE-README.md
cp vendor/argparse/manifest.json target/report-example/ARGPARSE-manifest.json
./target/debug/fino target/report-example/summarize.lua Cargo.toml .gitignore
```

Copy the complete `report-example` directory to relocate it. Fino's script-local
loader finds `report/summary.lua` beside `summarize.lua` from another cwd. The
generated example also runs in ordinary Lua with the complete tree:

```sh
LUA_PATH="/absolute/path/to/report-example/?.lua" lua /absolute/path/to/report-example/summarize.lua Cargo.toml .gitignore
```

Standard Lua does not supply Fino's script-root searcher. Fino embeds CLI loaders,
but ordinary Lua needs both `fino/cli.lua` and `fino/_argparse.lua`: the unchanged
argparse 0.7.2 engine uses that private module name. Retain its MIT license,
upstream README and pinned content manifest. The manifest describes original
vendor filenames; copying renames the engine to `_argparse.lua` without changing
its bytes. This recipe does not discover or bundle dependencies automatically.
No Fino-specific runtime functions are required by the emitted tool and copied
pure-Lua modules. Generated functions do not retain source-mode help metadata
by default.

`--check` compiles only the requested file; it does not recursively check required
modules. The two explicit commands above check both sources. Keeping the module
tree and checking/compiling dependencies are explicit responsibilities today.

## Verified workflow and remaining friction

Run `python3 tests/reporting_pty.py` for fixture counts, input order/duplicates,
missing files/usage, inert help/argument errors, literal option-shaped files,
positional tasks, module/CLI separation, other-cwd and real PATH/shebang use,
zero-return help with `-i`/embedding, live completion/help/source/inspection/mutation,
and complete relocated compiled delivery after removing the source tree.
Rust embedding checks guard module loads, file/process/exit effects and preserve
the returned mutable workspace. The process suite checks ordinary Lua when installed
and prints five local subprocess wall-time observations, without a performance
target or cross-runtime benchmark claim.

The current tool still uses standard Lua file/print I/O. CLI parsing removes its
demonstrated help/filename ambiguity while leaving counting and task composition
alone. Manual dependency-tree delivery remains packaging friction under P5.
The November 5 [roadmap](../ROADMAP.md) puts T1's real project-task workflow first.
C2's JSON library qualification and C3's explicit JSON report mode/checked output
remain selected support work afterward; neither is provided by C1.
