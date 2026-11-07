# Fino

A task runner and general-purpose Fennel tooling platform powered by Lua, with
an IEx-inspired REPL and an embeddable Rust runtime. The Babashka-style direction
puts project automation first: ordinary functions for tasks, Lua libraries for
shared capabilities, and a REPL for developing and inspecting the running tools.
Project discovery and ordinary-function task invocation are available now.
See the [next-phase roadmap](ROADMAP.md) for remaining
toolbox, execution and ecosystem work. This is an unreleased private development
project in the original spike directory, backed by the
[private repository](https://github.com/joshrotenberg/fino).

The executable, Cargo package and Rust library are named `fino`. The checkout
remains in its original `fennel-repl-spike` directory.

The roadmap uses [bb-playground](https://github.com/joshrotenberg/bb-playground)
as a concrete workflow reference, adapted to Fennel/Lua. Its task, toolbox,
standalone-script and verification examples guide future milestones alongside
the existing REPL and runner foundation.

Compatible Fennel/pure-Lua modules already work through require. Broader native
module and event-loop support is future work; the Lua 5.4 host does not yet provide
blanket access to every Lua package. Agent libraries remain optional consumers.

Milestones and next work are tracked in [ROADMAP.md](ROADMAP.md), with durable
implementation checkpoints in [docs/progress.md](docs/progress.md).
Start with the [outside-the-checkout quickstart](docs/quickstart.md) for a local
copy, first script/live values, ordinary project tasks, a prepared library and
compiled tools. It needs no global installation.
The [argv process library](docs/process.md), `require("fino.process")`, provides
bounded binary capture, child cwd/env and cooperative interruption on Unix.
Independent `stdout`/`stderr` options can [inherit host output](docs/process-output.md)
while retaining inspectable status; capture stays the default. Interactive stdin
and asynchronous process handles remain future work.

The [directory primitive](docs/filesystem.md), `require("fino.fs").mkdir`, supports
explicit single-directory or recursive preparation with native errors. The
example project's `prepare` task creates listed directories before compilation;
the compiler does not create parents implicitly.

The lazy [script CLI module](docs/cli.md), `require("fino.cli")`, parses explicit
argv and generates help without printing or exiting the host. The reporting
entry uses it for `--help`/`-h` and explicit `--` filename boundaries.

The lazy [JSON module](docs/json.md), `require("fino.json")`, reuses pinned
pure-Lua Lunajson factories with explicit null and array/object handling. It
returns values/errors without output and works in scripts, tasks, the REPL and
embedding. Empty arrays use `json.array()`; plain empty tables mean objects.
The [JSON example](examples/json/fino.toml) returns a live workspace:

```sh
./target/debug/fino --no-init --no-history --project examples/json -i --task decode '{"items":[null,{},[],false]}'
```

At the prompt, `(h workspace.encode)`, `(i workspace.value)` and
`(workspace.encode)` explore the current value. JSON limits, number/UTF-8 policy
and explicit ordinary-Lua delivery are documented in the module walkthrough.
The [fino.fnl project format](docs/fennel-project-loading.md) supplies executable
configuration with ordinary task functions; general JSON/TOML data libraries remain useful independently.
The lazy [TOML data module](docs/toml.md), `require("fino.toml")`, reuses a pinned
pure-Lua Tinytoml engine with a reproducible compatibility patch. Mutable empty
arrays/objects and explicit temporal values survive round trips; date-looking
strings stay strings. Expected failures return data and native interruption stays
typed. The [file workspace example](examples/toml/README.md) works as a script,
ordinary task function or live REPL value:

```sh
./target/debug/fino --no-init --no-history --project examples/toml -i --task inspect examples/toml/sample.toml
```

Edit `workspace.value`, then call `(workspace.encode)` to return TOML without
writing the file. Source/task help is lazy; explicit ordinary-Lua artifact delivery
and numeric/UTF-8/resource limits are documented in the walkthrough.

```sh
# Interactive shell, with an example startup toolkit
cargo run --locked -- --no-init --init examples/init.fnl

# Execute scripts through the same runtime
cargo run --locked -- examples/hello.fnl Ada
cargo run --locked -- examples/hello.lua Ada
cargo run --locked -- examples/summarize.fnl README.md
cargo run --locked -- examples/summarize.fnl Cargo.toml .gitignore

# Inline code and stdin as a complete script
cargo run --locked -- -e '(print (+ 20 22))'
printf '(print (+ 20 22))\n' | cargo run --locked -- -

# Embed it in another Rust host
cargo run --locked --example embed
cargo run --locked --example embed -- examples/summarize.fnl README.md

# Live application events and a cancellable native callback
cargo run --locked --example live

# Rust userdata with member completion, help, and live inspection
cargo run --locked --example objects
```

No system Lua or Fennel installation is needed. Fennel 1.6.1 and vendored Lua 5.4
are embedded in the executable. Rust dependencies are pinned in Cargo.lock.
See the [embedding walkthrough](docs/embedding.md) and
[local build/copy guide](docs/local-running.md) for ownership, shutdown, examples,
and the current script-runner limits.

The [multi-file reporting walkthrough](docs/reporting.md) develops a real command
as a reusable Fennel module, explores its returned workspace, and compiles and
relocates the complete module tree.

The optional [Finocchio compatibility example](docs/schema-compatibility.md)
qualifies a pinned portable schema/contract library in scripts, the REPL and
emitted Lua, with explicit error capture and presentation. It is not bundled into
Fino's runtime or loaded automatically.

[Project/task discovery](docs/projects.md) supports data-only `fino.toml` and
executable `fino.fnl`, with explicit module paths and ordinary functions.
`--tasks`/`--task-help NAME` never dispatch task bodies. TOML queries read static
metadata; Fennel queries evaluate config setup. `--task NAME` invokes one function
with optional `-i` live-result inspection. If both project files exist in one
directory, select a file explicitly. Try:

```sh
./target/debug/fino --project examples/project-fennel --tasks
./target/debug/fino --no-init --no-history --project examples/project-fennel -i --task hello Ada
```
The included comparison task composes reporting functions serially, passing live
values and preserving prior output on failure; no dependency-graph DSL is required.
The project-owned [development tasks](docs/development-tasks.md) include a check
that runs formatting validation then strict Clippy using ordinary functions and live process results:
`fino --project dev --task check cargo ROOT`. Select the dev project and child
ROOT explicitly; static task discovery and existing example projects stay separate.
`fino --project dev --task build cargo ROOT` builds all Cargo targets offline and
locked, retaining its live result with the same output/status policy.
`fino --project dev --task test cargo ROOT` runs Cargo tests offline/locked with
the same inspectable results. The opt-in `fino --project dev/fennel --task test`
facade defaults to `cargo` and the resolved checkout root. Supply one literal
argument to override Cargo, or two to override Cargo and root; help/listing does
not load task dependencies. The reusable `fino_dev.verify-rust(CARGO, ROOT)`
function composes check, test and build serially, retaining original workspaces
and stopping on failure. Run it as `fino --project dev/fennel --task verify-rust`
with defaults, or `fino --project dev --task verify-rust cargo ROOT` explicitly.
This verifies Rust; the full PTY/codec acceptance gate remains separate.
The [local compiler task](docs/build-task.md) uses the process library to compile
explicit source/output pairs, retain captured results for inspection and stop on
failure while preserving earlier artifacts.

## Interactive experience

- Rustyline editing, persistent history, Ctrl-R search, history hints, editable
  multiline buffers, and bracketed paste.
- Tab completes Fennel forms, macros, live local bindings, global names, table
  members, described Rust objects, and comma commands. Supports Unicode local names.
- Colored prompts, strings, keywords, numbers, forms, comments, and errors.
  `--color auto|always|never`; auto respects NO_COLOR and TERM=dumb.
- `(h)` for help; `(h function)` for signatures/docstrings; `(i value)` for
  inspection; `(h object :member)` for Rust member documentation.
  `,doc FORM` handles language macros and special forms.
- Functions defined in executed Fennel scripts keep signatures/docstrings for
  help after `-i`, including aliases and returned closures; inline/stdin sources
  and embedding use the same behavior. Emitted Lua remains independent of this
  runtime metadata registration.
- `(s function)` for retained definition source; `(s object :member)` for native
  metadata; `(repl.search "text")` searches loaded names/docs without getters.
- `(page value)` (also `repl.page`) opens a pager explicitly. Use `(page (h))`,
  `(page (i value))`, or `(page (v 3))` for help, inspection, and live retained values.
- Shared rendering defaults and per-call depth/length controls. Use
  `(repl.render (v 3) {:depth 8 :length false})` to expand a retained live value.
- `,edit` opens an external editor; `,edit last` reuses the last submitted source,
  and `,edit draft` reopens a saved draft. Returned source stays editable at the
  prompt; Enter submits it and Ctrl-C cancels without executing it.
- Numbered results: `(v 3)` retrieves the first value from evaluation 3; `(v)`
  retrieves the latest retained result. Retains 100 evaluations that produce at least
  one value, including nil/false. Successful zero-value evaluations are not numbered.
  Startup values and comma-command output do not occupy result history. Multiple
  return values are printed; v retrieves only the first. Values are live references.
- Fennel commands including `,help`, `,apropos`, `,find`, and a workspace `,reload`
  that preserves old references. `,load` evaluates Fennel files in live scope; use
  `,exit` to leave. EOF returns control to the host. Expression errors leave the session usable.
- Parse/compile errors show source locations, excerpts, Unicode-aware carets,
  and Fennel's suggestions. Runtime failures show source lines and user stack
  frames, including functions defined in earlier inputs or startup files.
- Ctrl-C clears pending editor input. On Unix, the CLI also interrupts executing
  Lua/Fennel code and returns to the same session, retaining earlier locals and
  macros. Cooperative Rust callbacks can observe the same interrupt handle.
- Background application output uses the editor's external printer to redraw
  unfinished input. `(repl.emit "message")` uses the same route as Rust producers.

With the example startup file:

```fennel
(greet :Ada)
(twice 21)
(h twice)
(h greet)
(i {:kind :task :status :running})
(unless false :hello)
```

Piped input uses the same Fennel session without prompts, banners, editing, or
persistent history. Results go to stdout and errors to stderr. Runtime values
and macros persist between forms, including forms on the same submitted line.

## Value rendering

Ordinary results, value help, inspection, source/search documents, and explicit
paging share this VM's defaults: `depth = 4`, `length = 8000`. Depth accepts an
integer from 1 through 128, following Fennel's view semantics: the root table is
level 1, and a table at the configured depth displays `{...}` or `[...]` instead
of its contents. Cycle/reference labels continue to use Fennel's normal notation.
Formatted document wrappers do not consume an additional depth level.

Length is a positive integer counting Unicode codepoints in each formatted value
or document, including whitespace and quotes, rather than terminal columns or
collection entries. A separate `... <rendering truncated: length N; ...>` marker
explains omitted text and how to request more. The marker is outside that budget;
display may end inside a table or string and is not promised to be readable code.
`false` disables the length cap. Multibyte Unicode characters are not split.
Multiple return values each get their own budget.

```fennel
(repl.render_options)                      ; a copy of current defaults
(repl.configure_render {:depth 6 :length 12000})
(repl.render (v 3) {:depth 8 :length false}) ; expand a live retained value
(i object {:depth 8 :length false})         ; take and format a richer snapshot
(page (v 3) {:depth 8 :length false})        ; same controls through the pager
(page (h object) {:length false})           ; read the whole help document
```

`configure_render` validates the whole update before changing anything, retains
omitted settings, and returns no values or result number. Settings are per VM and
persist across sessions in that VM. Put preferences in `.repl.fnl` or the user init
file for interactive use; script mode continues to skip those files. Scripts and
embedding hosts can call these same helpers explicitly. Ordinary `print`, application
output, diagnostics, and native Fennel comma-command help are unaffected; workspace
`,find` uses the shared document renderer.

Rendering never replaces a retained value with its text: `(v n)` still returns the
actual table, function, userdata, nil, or false. `repl.render` returns a formatted
document and occupies a normal result slot when evaluated; `page` does not.
Explicit document overrides survive the outer result printer. Documents hold a
snapshot of formatted text; expand depth when creating an inspection document,
as in `(page (i object {:depth 8 :length false}))`. Increasing depth afterward
cannot restore fields omitted from that snapshot. Their `.text` field contains
the preformatted text before the display length cap, for existing embedding uses.

These are presentation controls, not evaluation or allocation budgets: the pinned
Fennel formatter can traverse a whole table graph and build its formatted text
before clipping. Custom views and inspectors are trusted application code. Rust
objects use their cheap summaries when nested; only explicit `i` calls take their
inspection snapshots. Configuration and completion do not take snapshots.

## Paging

`page` uses the ordinary value printer, including Rust object summaries. Help and
inspection documents retain their readable formatting; strings retain their value
representation (quotes/escapes). It returns no values and does not occupy result
history. Values are formatted when requested; a retained table or object reflects
its current state. Inspection snapshots occur only when explicitly requested.

Interactive terminals use `$PAGER`, defaulting to `less -FRX`. For example:

```sh
PAGER='less -R' cargo run --locked
PAGER='"/path with spaces/my-pager" --argument "two words"' cargo run --locked
```

Quoting separates executable arguments; there is no shell execution, substitution,
redirection, or expansion. Set PAGER to an empty string to disable paging. A missing
pager or malformed configuration reports the problem and displays plain output.
Early pipe closure is a normal quit; nonzero exit codes are reported. Scripts,
piped REPLs, and startup files always print plainly without parsing PAGER or
launching a child. There is no automatic paging.

Requests are presented after the current form finishes, including before a later
runtime error is reported. Up to 32 requests can be pending per form. Paging
does not roll back evaluation; quitting or cancelling the pager resumes the same
session. On Unix the frontend restores terminal attributes and reaps the child.
Background output waits in the existing bounded route while the pager owns the
screen; producers retain the same backpressure behavior. Paging starts between
editor reads, so it does not take over an unfinished editor buffer. Terminal/process
behavior is covered on macOS with real PTYs; other platforms remain unverified.

## External editor

At an interactive prompt:

```text
,edit          fresh Fennel draft
,edit last     last submitted source in this session, including a failed expression
,edit draft    most recent saved draft after editor failure, cancellation, or code error
```

The frontend honors the first nonempty `$VISUAL` or `$EDITOR`, defaulting to `vi`.
Executable arguments use the same quoting rules as PAGER. For example:

```sh
VISUAL='vim -u NONE -n -i NONE' cargo run --locked
EDITOR='"/path with spaces/editor" --wait' VISUAL='' cargo run --locked
```

The draft path is passed as one argument, with no shell execution or expansion.
GUI editors need their own wait option so their process stays until editing ends.
The draft is a private `.fnl` temporary file; editors that save by replacing the
file are supported. After a successful editor exit, nonempty UTF-8 source appears
in the ordinary editable prompt. This includes unchanged source from `,edit last`
or `,edit draft`. Enter validates/submits it through the same Session input boundary;
incomplete expressions remain editable. Ctrl-C discards the inline review buffer
and keeps the file last saved by the external editor. Unsaved inline changes are
not recoverable after Ctrl-C. An empty file submits nothing.

Earlier locals, macros, Rust objects, and retained values remain live. Normal
`<repl:N>` source diagnostics apply, including line locations inside multiline
drafts and functions retained from earlier submissions. Editor commands do not
occupy result numbers or replace the previous source. Accepted source is added to
ordinary history. `last` refers to source accepted in this process, independently
of persisted history or successful result numbers.

Editor launch/configuration/read failures, nonzero exit, and Ctrl-C preserve the
draft file and print its path. Expression errors also retain the submitted draft;
effects from earlier forms remain. Use `,edit draft` to retry. Starting another
fresh/last draft keeps the previous failed file on disk and reports its path;
only the most recent draft is selected by `,edit draft`. Retained files survive
REPL exit for manual recovery/cleanup. Successful submission and empty drafts
remove their temporary file.

The frontend restores Unix terminal attributes and waits/reaps the editor child.
Background application output waits in its existing bounded route while editing,
then redraws the returned buffer. Commands are handled only at the top-level
terminal input boundary; piped input reports that an interactive terminal is
required, and scripts/startup files never gain an implicit editor launch.
macOS is covered with fixtures, real PTYs, and system Vim; other platforms remain
unverified.

## Diagnostics

For example, `(+ 1 missing)` reports:

```text
Compile error: unknown identifier: missing
 --> <repl:1>:1:6
  |
1 | (+ 1 missing)
  |      ^
```

`<repl:N>` identifies submitted input, independently of successful result numbers.
Multiline input keeps one identity. Runtime frames report line locations; caret
columns are supplied by the parser/compiler. Tabs use four-column stops and
wide Unicode characters are accounted for when displaying carets. Diagnostic
colors follow `--color`; plain output contains no diagnostic ANSI escapes.

The source registry retains the most recent 128 compiled chunks across REPL forms
and observed file loads, so recent definitions keep their source after later inputs.
Expired or uncertain mappings
are omitted. Traces show up to 12 user frames, omit interpreter plumbing, and
retain Lua's normal tail-call limitations. Observed Fennel file/module loads and
Lua script/helper loads retain versioned source snapshots; edits/reloads preserve
old functions' excerpts until eviction. Unobserved file frames use disk excerpts,
which can differ after edits.
Macro failures preserve their cause and point to the invocation. A read-only
traceback helper exists privately for Fennel's compiler; the full Lua debug
library remains unavailable. Source tracking adapts the pinned Fennel 1.6.1
parser/compiler/loader/eval/dofile interfaces; rerun the diagnostic and discovery
checks when upgrading it.

## Source and discovery

```fennel
(s greet)                         ; definition location and retained line excerpt
(s counter :increment)            ; static native member documentation
(page (s greet))                  ; use the normal explicit pager
(repl.search "greet")             ; names or documentation containing literal text
(repl.source_info greet)          ; structured lookup for scripts/embedders
```

`,find greet` uses the same lookup with a raw name/path. It supports aliases,
Unicode names, plain table paths, and described Rust members (`counter:increment`
or `counter.value`). It never evaluates a supplied expression, reads a userdata
getter, or follows table `__index`. Unsupported paths report an error without
ending the session. `,find` does not consume a result number. This replaces the
upstream debug-library implementation, which cannot run in this VM. Ordinary
`(s expression)` first evaluates its argument as usual, then inspects the value.

`repl.source_info` returns `status` and available metadata: `filename`, `line`,
`last_line`, `excerpt`, `truncated`, or `reason`. Status is `available` for a retained
source snapshot, `location` for an unobserved Lua file function's actual definition
coordinates, `native` for native bindings/objects, `expired` after eviction, or
`unavailable` when a mapping cannot be established. Rust members also return
`signature`/`doc`. The formatted `s` helper uses a line excerpt, up to 80 mapped
definition lines, with a truncation marker. It does not promise exact form columns;
definitions sharing a source line share that line's excerpt. Displayed controls
are escaped and invalid source bytes are shown lossily; structured excerpts retain
their original bytes.

Recent REPL/startup/`,load` definitions, required Fennel modules, and Fennel/Lua
files run by the runtime or `repl.load_file` use the shared 128-chunk diagnostic
registry. File snapshots come from the source passed to the evaluator, so older
functions keep their original source after edits, reloads, or deletion. The public
Fennel eval/dofile paths are observed through pinned-version adapters without
exposing Lua debug facilities. Plain Lua require/loadfile can bypass capture;
lookup then reports location only and does not read a possibly changed file.
Embedded/internal or dynamically named untracked functions explain unavailable
source. Expiration discards source metadata while keeping the live value intact.

Search uses a literal substring with ASCII case folding; Unicode text is matched
literally. It scans saved locals, globals, loaded module tables, and registered
Rust types/members. Rows include names, kinds, and the first line of documentation;
module rows use a `module/NAME.member` label. Functions/getters/inspectors and table
metamethods are never called. Raw traversal is limited to depth 3, 4096 entries,
and 60 matches; limits are reported and aliases are kept when reachable within
those bounds. Results are sorted. Macros/special forms remain a separate namespace:
use `,doc FORM` for their documentation. `s`/search documents also work with paging,
scripts, and piped REPL output.

## Startup files

REPL startup order:

1. `$XDG_CONFIG_HOME/fennel-repl/init.fnl`, defaulting to
   `~/.config/fennel-repl/init.fnl`.
2. `.repl.fnl` in the current working directory.
3. Each explicit `--init FILE`, in command-line order.

These are ordinary Fennel forms evaluated in the actual session scope. Locals,
functions, docstrings, and macros remain available. Successful startup results are
hidden; explicit print calls still print. A startup error stops launch, names the
file, and exits nonzero; effects from prior forms are not rolled back.

`--no-init` skips automatic user/project files. Explicit --init files still load.
Missing automatic files are ignored; missing explicit files are errors. Empty or
relative XDG_CONFIG_HOME/XDG_STATE_HOME values fall back to their HOME defaults.

History defaults to `$XDG_STATE_HOME/fennel-repl/history`, or
`~/.local/state/fennel-repl/history`. Use --history FILE or --no-history.

Fino retains these existing startup/history paths and `.repl.fnl` so the name
change preserves saved configuration and history. The `fnl[n]>` prompt is unchanged.
Entries starting with a space are excluded. History saves on a normal shell exit.

## Scripts

Select a file, stdin (`-`), or inline code (`-e CODE`) for script mode. No source
argument retains the Fennel REPL, including the existing piped REPL behavior.
All script sources run as a single chunk, skip REPL init files (including explicit
`--init`) during execution, have no banner/history/pager, and do not implicitly
print returned values.
Use `print` or `io.write` for output. Parse/compile/runtime failures exit 1 and stop
that chunk; successful scripts exit 0. Unix interruption during evaluation exits 130.
As before, earlier runtime/compile-time macro effects are not rolled back.

```sh
fino script.fnl hello --verbose
fino -e '(print (. arg 1) ...)' hello --verbose
cat script.fnl | fino - hello --verbose
fino --language lua -e 'print(io.read("*a"))'
```

Options stop at the filename, `-`, or the code following `-e`. Everything after
that belongs to the script, including `--help`, `--language`, `--`, or another `-e`.
This first increment executes one inline chunk, not a chain of `-e` options. Place
all host options first. `-- FILE` handles dash-prefixed filenames. `-` still means
stdin after `--`; use `./-` to name a file literally called `-`. Empty code/stdin
is a valid empty program. `-e` without a code argument is an error.

`arg[0]` is the supplied file path, `<stdin>` or `<command>`. `arg[1...]` and varargs
contain the supplied script arguments unchanged. The same labels appear in source
diagnostics. Stdin mode reads all source bytes until EOF before compiling/executing;
the program then sees EOF on stdin. File and inline modes leave stdin available to
the program. Without `-`, piped REPL input still evaluates form by form, prints
values, and recovers after expression errors; it is not a batch script.

Language selection is explicit and deterministic. `.fnl` and extensionless paths
use Fennel, `.lua` paths use Lua, and stdin/inline code default to Fennel. Put
`--language fennel|lua` before the source to override this, including files with
other suffixes. No syntax or shebang sniffing is used, and `--language` without a
script source is rejected; it does not select an interactive Lua frontend.

For an extensionless executable Fennel script, save this as `hello`, mark it
executable with `chmod +x hello`, and put the runner on PATH:

```fennel
#!/usr/bin/env fino
(print "Hello" (or (. arg 1) "world"))
```

For an extensionless Lua script, use
`#!/usr/bin/env -S fino --language lua` on hosts with `env -S` support.
The selected language wins over any shebang text. Both languages preserve the
shebang newline for diagnostics; invoking `runner FILE` does not require an
executable bit, while direct `./FILE` execution follows the OS's permission rules.
File scripts automatically search for modules beside the script before the normal
file searchers. See [script-local modules](#script-local-modules) below. The process
working directory does not change, so ordinary relative file I/O still uses the
directory you launched from.

### Compile Fennel to Lua

Put `--compile` before a file, stdin (`-`), or inline (`-e CODE`) source. Use
`-o FILE` (or `--output FILE`) before the source to write Lua directly to a file.
Without `-o`, generated Lua goes to stdout for ordinary shell redirection:

```sh
fino --compile -o script.lua script.fnl
cat script.fnl | fino --compile -o script.lua -
fino --compile -o hello.lua -e '(print "Hello from Lua")'
fino --compile script.fnl > script.lua
fino --compile -e '(print "Hello from Lua")' > hello.lua
fino hello.lua
```

`-o` requires `--compile`, a nonempty filename and an existing parent directory.
Relative output paths use the launch cwd. A successful file write is silent on
stdout; compiler messages and diagnostics still go to stderr. `-o -` explicitly
selects stdout; use `-o ./-` for a file literally named `-`. Like all host options,
`-o` must precede the source; later tokens are script arguments. Repeated output
options are rejected.

Named output is staged in the destination directory only after successful
compilation and output drain. The staged bytes (including the normal final newline)
are flushed/synced, then committed with an atomic replacement. Compile errors,
compiler interruption and staging-write failures leave an existing destination
intact; failed staging files are removed. Existing regular files can be replaced
with their permission bits preserved. New files use private temporary-file
permissions (0600 subject to umask on Unix). Read-only destinations, final symlinks (including
dangling links), directories/special files and paths that alias the input script
(including Unix hard links) are rejected. The destination is checked before
compilation and again at commit. The runtime/compiler still retains its normal
compile-time effects; file staging does not roll those back.

Compile mode always reads **Fennel**, regardless of filename suffix. This includes
extensionless executables and files with arbitrary suffixes; a shebang is stripped
while retaining its source newline. `--language fennel` is allowed but redundant;
`--language lua`, `--check` and `-i` conflict with `--compile`. A source is required,
and options still stop at that source. It compiles one chunk per invocation; later
arguments are not compiled or evaluated.

The script body is not called, and startup/history/paging are skipped. File/inline
compilation leaves program stdin alone; explicit stdin source reads until EOF.
Fennel macros, macro imports and `eval-compiler` still execute, with the same
strict known-host globals plus `arg`, scoped sibling macro lookup, cache/effect
and cancellation behavior as `--check`. Compiler messages, native stdout writes
and queued application output go to stderr in this CLI mode, keeping stdout for
Lua bytes alone when no file destination is selected. No Lua is emitted until
compilation and generated-Lua validation succeed. The CLI adds a trailing newline
when needed and never colors the code.
Source/compile/I/O failures exit 1; Unix interruption during compilation exits 130.
A closed downstream pipe reports a write failure rather than panicking.

Output is source accepted by this runtime's Lua 5.4, not bytecode or a bundled
executable. No separate source map is emitted; saved-artifact runtime diagnostics
use Lua file/line locations. Macro definitions/imports are expanded; ordinary
runtime `require` calls and host helpers remain dependencies. Runtime modules are
not bundled or rewritten to absolute paths. A compiled file's module root when run here is its
own location, not the original Fennel file's directory. Keep a matching module tree
beside it or configure paths; a plain Lua host needs compiled Lua dependencies or
its own Fennel searcher. Host globals such as `repl` still require the embedding
host. Compiler `include` retains its existing explicit behavior.

The CLI currently requires Unix for process-wide stdout isolation. It saves the
original output descriptor, directs compiler stdout to stderr until process exit
(including buffered native writes), then writes only the finished artifact to the
saved stdout destination or commits the named output file. Non-Unix CLI compilation
reports unsupported; the embedding
`Runtime::compile_file` / `compile_source` APIs have no descriptor redirection and
leave I/O ownership with the host. Compilation executes trusted compile-time code
and is not a sandbox.

### Check a script without running its body

Put `--check` before a file, stdin (`-`), or inline (`-e CODE`) source:

```sh
fino --check script.fnl
cat script.fnl | fino --check -
fino --check -e '(local café 1) (+ café missing)'
fino --check --language lua script.txt
```

Fennel checking parses and compiles the whole chunk with the same known globals
as script execution, including the runner-provided `arg`. It catches unknown
identifiers, invalid forms, macro expansion failures and invalid emitted Lua.
Lua checking loads the chunk as text without calling it. Both retain source names,
shebang line numbers and the existing structured diagnostics. Success exits 0;
errors exit 1; Unix interruption during compilation exits 130.

The script's runtime body is never called: runtime `print`, file writes, loops,
input reads and ordinary `require` calls do not run. There is no REPL, startup
file loading, history or automatic pager. File/inline checks leave stdin alone;
`--check -` collects the complete chunk until EOF before checking it. Success is
quiet unless compile-time code itself produces output. `--check` requires a source
and cannot be combined with `-i`. Options still stop at the source; a later
`--check` is a script argument, and script arguments are not evaluated by checking.

Fennel compilation **executes compile-time code**: macros, macro imports and
`eval-compiler` can perform I/O or other effects. This is compilation of trusted
code, not a sandbox or a side-effect-free parse. File checks use the same scoped
script-target root for sibling macro imports, with normal cache/fallback behavior;
inline/stdin labels do not create roots. Effects/caches from compilation persist
even on failure. Normal compiler `include` behavior also applies. Ordinary runtime
dependencies are not recursively checked, and success does not establish runtime
correctness or type safety. Lua's unresolved global names are runtime lookups and
are not syntax errors.

### Run a script, then inspect it

Put `-i` before the source to enter the Fennel REPL after successful execution:

```sh
fino -i script.fnl hello
fino --no-init --no-history -i -e '(values {:answer 42} false nil)'
fino -i --language lua -e 'return {answer = 42}, false'
fino -i examples/summarize.fnl README.md
```

```fennel
(i workspace)                 ; the first return value
script-results.n              ; exact number of returns
(. script-results 2)           ; second return, false in the inline examples
(= workspace (. script-results 1)) ; same live value
```

`workspace` is nil when the first return is nil or the script returns no values;
it is still a valid session binding. `script-results` is a packed table indexed
from 1, with `n` preserving the count including nil holes/trailing nils. Use `n`,
not Lua's length operator, to distinguish those cases. These bindings retain the
actual tables, functions and Rust objects in the same VM. Completion, help,
inspection, source lookup and mutation work normally. Script locals/macros stay
private; `arg` keeps the script filename/arguments. Returns are not automatically
printed or added to `(v n)` history; prompt numbering starts at 1.

After successful execution and queued script output draining, bindings are seeded
before the usual user/project/explicit REPL startup files. Startup can reference
them or deliberately redefine them. `--no-init`, `--init`, history and color options
apply to this REPL normally. Script failures still exit 1, and evaluation
interruption exits 130 on Unix, without entering a prompt. A startup failure also
exits with its existing diagnostic; earlier script effects remain visible.

The automatic script-local module root ends when the script returns, as usual.
Loaded modules remain cached; uncached imports made later in the REPL or an
exported closure use the normal host paths. Load dependencies before returning or
configure persistent paths explicitly. The process directory remains unchanged.

File/inline scripts leave stdin available to the program and then the REPL.
`-i -` reads source until EOF first: Ctrl-D at an empty terminal line completes
source collection, after which new terminal input goes to the REPL. A pipe stays
at EOF, so piped stdin source has no remaining REPL input and ends quietly. To
pipe follow-up expressions, use a file or `-e` for the script instead. `-i` without
a source is an ordinary REPL; `-i` after a source is a script argument.

`examples/summarize.fnl FILE [FILE ...]` prints byte/line/word counts, with ordered
rows and a total for multiple files, and returns a table with documented helpers.
Add `--format json` for one document with ordered file rows and totals; text is
the default. `(workspace.data)` snapshots current values and `(workspace.json)`
encodes them without printing. See the [JSON report contract](docs/report-json.md).
The entry checks data writes and flushes; closed readers fail with status 1.
Its `--help`/`-h` shows generated help before loading report code or reading inputs;
use `summarize.fnl -- --help` for a literal option-shaped filename. The ordinary
report module and project task still accept positional filenames.
See the [reporting walkthrough](docs/reporting.md). The `embed` Rust example uses the same public
`terminal::run_with_results` handoff and adds a native host binding. See
[the walkthrough](docs/embedding.md) for commands and the script's counting rules.

Lua and Fennel share values, host bindings, libraries, and the module cache.
Lua scripts also accept byte-oriented source, matching Lua string behavior.
Either language can require Fennel modules because the runtime installs Fennel's
module searcher. Interactive syntax is currently Fennel only. A future Lua
frontend will need its own completeness, completion, highlighting, and scope
behavior; terminal editing/history and runtime services can be reused.

## Script-local modules

A file-backed script can require sibling Lua/Fennel modules from any launch
directory. For example:

```text
my-tool/
  task.fnl
  helpers.fnl
  config.lua
  format/
    init.fnl
    columns.lua
```

```fennel
;; task.fnl
(local helpers (require :helpers))
(local config (require :config))
(local format (require :format))
;; Inside format/init.fnl, use (require :format.columns).
(print (helpers.run config format))
```

`fino /path/to/my-tool/task.fnl` works without changing into my-tool.
The same rule applies to Lua scripts, extensionless executables, explicit language
overrides and the Rust `run_file` / `run_file_with_language` APIs. For a symlinked
script the root is the resolved target's directory, while `arg[0]` and entry-script
diagnostics keep the supplied invocation path. The executable's directory plays
no role. Spaces, Unicode, `;` and `?` in the script directory are literal filenames,
not path-template separators/placeholders.

Resolution order for ordinary `require` is:

1. An existing `package.loaded` value, then the normal preload searcher.
2. Under the entry script's root: `NAME.lua`, `NAME/init.lua`, `NAME.fnl`,
   `NAME/init.fnl`, with dots in NAME mapping to directory separators.
3. Existing host searchers and configured Lua/Fennel paths, in their normal order.

All local candidates precede the fallback, so a local Fennel module wins over a
working-directory Lua file of the same name. A local Lua module wins if both local
languages exist. A selected module's syntax/runtime error is reported; it does
not silently try another language/copy. Missing modules report local candidates
as well as the normal loader errors. Host custom searchers inserted earlier can
still override this policy; native C module loading remains disabled.

Fennel macro imports use their separate compiler environment and macro cache.
Local candidates follow the pinned Fennel order: `NAME.fnlm`, `NAME/init.fnlm`,
`NAME.fnl`, `NAME/init-macros.fnl`, `NAME/init.fnl`, then Lua's `NAME.lua` and
`NAME/init.lua`, before the normal macro searchers/paths. This also works when a
Lua script requires a Fennel module that imports sibling macros. Compiler `include`
path resolution is not changed by this require/import feature.

The script root covers transitive imports and child coroutines resumed during
that file execution. It stays rooted at the entry script; individual modules do
not rebase bare names to their own directory. Use qualified names such as
`format.columns` for subdirectories. Relative `io.open` paths, project startup
files and ordinary cwd-based fallback keep their existing meaning. The runtime
does not edit `package.path`, `fennel.path`, or `fennel["macro-path"]`.

For embedding, the automatic root unwinds on return, error or interruption.
Already-loaded values stay live and cached, including across runs of different
scripts; the runtime does not isolate or clear module/macro caches. Thus an
existing cached module wins even if a later script has a different sibling copy.
Use explicit cache/reload policy or separate runtimes when you need isolation.
Uncached imports made later by exported closures or the REPL use the host paths;
preload those dependencies during the file run or configure long-lived host paths.
Explicit path changes made by application code remain its ordinary side effects.

`-e`, stdin, the REPL and `run_source` have no automatic file root, even if a raw
source label looks like a filename. They continue using host paths/cwd. The Lua
`repl.load_file` helper and `,load` do not establish a new script root either;
when called during a file run they inherit its active root. This does not add a
new CLI search-path flag or change reload/source-file loading scope semantics.

## Loading and reloading tools

Choose the scope and cache behavior you need:

| Operation | Behavior |
| --- | --- |
| `(require :tools)` | Normal Lua/Fennel module cache; returns the cached module when present. |
| `(repl.reload :tools)` | Executes a fresh require, replacing this cache entry; returns the new module value. |
| `(repl.load_file "tools.fnl")` | Executes a `.fnl` or `.lua` file as an independent chunk in shared globals; returns all values. |
| `,load "tools.fnl"` | Evaluates Fennel forms in the current REPL scope, retaining locals and macros. |

For a module edit/reload loop:

```fennel
(var tools (require :tools))
(local earlier tools)
(local earlier-fn tools.greet)
;; edit tools.lua or tools.fnl, then:
(set tools (repl.reload :tools))
(h tools.greet)
(h earlier-fn)
```

`tools` now refers to the fresh value. `earlier`, `earlier-fn`, and retained results
still refer to their original values. New table members complete immediately and
help describes the actual function passed to it. Required Fennel modules retain
function docstrings/arguments; Lua functions can attach metadata with `repl.doc`.

`,reload tools` uses the same cache policy, prints a status, and leaves result
numbering unchanged. Rebind with `require` afterward to use the fresh module.
This overrides the upstream Fennel command that updates old module tables in place.
Only the named runtime module is reloaded. Dependencies and Fennel macro-module
caches keep their current state; earlier compiled code keeps its macro expansion.

On reload failure the previous `package.loaded[name]` binding is restored, including
false or absent entries, and the session remains usable. Mutations to globals/old
tables, dependency loads, I/O, and other effects remain. New globals created by
loaders become available to REPL compilation/completion even after a partial
failure. Errors preserve their source/stack through the protected loader boundary
where the underlying loader provides that information. Observed Fennel module
snapshots retain old excerpts until source-registry eviction; unobserved file
frames still read their current disk excerpts.

Modules already installed with `repl.use` reject reload with a clear unsupported
replacement error before execution. Their exports, docs, and inspectors stay
installed. `repl.use` still rejects conflicting names/different extension tables;
there is no replacement/unload API. The `fennel`, `fennel.*`, `repl`, and `repl.*`
interpreter-support namespaces also reject reload.

To iterate on startup tools, `,load` defaults to `.repl.fnl` in the current directory.
It works in interactive and piped REPLs; explicit paths use shell-style quoting
without expansion. Loaded forms occupy numbered results as typed forms do; input
history records the `,load` command.
Redefined functions/macros become current bindings while earlier aliases/closures
retain their values. Loaded text becomes available to `,edit last`. File diagnostics
use the supplied filename and actual file lines; following typed inputs return to
`<repl:N>` identities. Missing/unsupported/incomplete files leave the prompt usable;
an incomplete file is rejected before evaluating any of its forms.

`,load` follows the existing REPL's form-by-form recovery: runtime errors can be
followed by execution of later forms in the file, while parse/compile errors clear
the remaining input. Already applied effects remain. Use `repl.load_file` for a
separate chunk that stops execution on an error. Chunk locals/macros stay private;
shared globals and host objects remain available, `arg` stays unchanged, and no
module-cache entry is created. Lua shebangs and Fennel shebangs are accepted, and
nil/false/multiple return values are preserved. These helpers also work in scripts.

## Extensions

An extension is an ordinary module returning a table. `repl.use` installs its
exports, documentation, and inspectors. See examples/tools.fnl and examples/init.fnl.
No package manager or dynamic Rust plugin ABI is involved.

```fennel
{:name :my.tools
 :exports {:hello (fn [name] (.. "Hello, " name))}
 :docs {:hello {:args [:name] :doc "Greet someone by name."}}
 :inspectors [{:name "Task"
               :test (fn [x] (and (= :table (type x)) (= :task x.kind)))
               :inspect (fn [x] (.. "status: " x.status))}]}
```

Load it with `(repl.use (require :my.tools))`. Exports become globals available
for completion, help, and evaluation. Existing globals cannot be overwritten.
Registering the same extension table again is idempotent; a different extension
with the same name is rejected. Registration validates supported fields before
installing exports. Extension replacement/unloading is not implemented yet.
Inspectors run in registration order, and the first matching inspector supplies
`i`'s display. A regular fn docstring works automatically; `repl.doc` attaches
metadata to Rust callbacks or other functions.

In a script, compilation sees the whole file before extension registration runs.
Use module locals or explicit `_G.hello` for newly installed globals, as shown in
examples/hello.fnl. The REPL compiles forms successively, so newly installed globals
are available by name in subsequent forms.

## Rust objects

The `objects` example exposes a mutable Rust `Counter` as real mlua userdata:

```fennel
counter                     ; #<Counter value=0>
(h counter)                 ; type overview, field names, method signatures
(h counter :increment)      ; signature and documentation for one member
(counter:increment 7)        ; 7
counter.value               ; 7
(i counter)                 ; Counter, followed by {:value 7}
(local café counter)        ; aliases retain identity and metadata
(café:reset)                ; 0
```

Try `counter.<Tab>` for fields and methods, `counter:<Tab>` for methods only,
or `(counter:inc<Tab> 7)`. Completion follows local aliases and plain table
paths such as `workspace.job:`. Normal result printing gives compact summaries,
including objects nested inside tables. `(i object)` requests a fresh snapshot;
retained results and aliases refer to the live object.

Implement ordinary `mlua::UserData` for the bindings, then `ReplObject` for the
interactive description. Its `TYPE: ObjectType` contains a name, overview, and
`ObjectMember::field(name, doc)` / `ObjectMember::method(name, args, doc)` entries.
Method arguments omit the implicit receiver. `summary(&self)` returns a cheap
compact display; `inspect(&self, lua)` returns a Lua value containing the current
snapshot. See [examples/objects.rs](examples/objects.rs) for the complete host.

`runtime.create_object(value)` registers the description and returns userdata.
Alternatively, call `runtime.register_object_type::<T>()` once and create userdata
normally through mlua, including from native callbacks. The description applies
to all instances of that Rust type in the VM. Re-registering the same type is
inert; different Rust types must have distinct display names. Invalid or duplicate
member names fail registration before installing the description.

Object member completion and `(h object ...)` use static metadata, without
calling field getters, methods, `summary`, or `inspect`. They work while the host
holds a mutable borrow. Printing temporarily unavailable objects gives a fallback;
inspection reports borrow errors through the normal recoverable error path.
Completion does not traverse userdata getters to discover nested objects.

Descriptions are an explicit, curated surface: keep them consistent with the
mlua bindings. They do not enforce access restrictions or discover unlisted
methods. Userdata without a description retain ordinary mlua behavior and generic
inspection. The same metadata and help/inspection functions work in Lua and Fennel
scripts; only the interactive Fennel frontend supplies Tab completion.

## Embedding and boundaries

`Runtime::new()` creates the VM and installs Fennel plus the repl module.
`Runtime::lua()` exposes mlua for application functions, modules, and userdata.
`run_file` executes Lua/Fennel scripts; `terminal::run` starts the shell.
`run_source(bytes, name, ScriptLanguage, args)` executes caller-supplied code using
the same script boundary and actual return values; `name` sets diagnostics and
`arg[0]`. `run_file_with_language` explicitly overrides filename inference. Neither
method reads stdin or automatically creates a session. Hosts own source collection.
`Session` exposes read/result/error/presentation events independently of terminal I/O, for
future editor integrations. Start with Continue; submit newline-terminated source
only after Read; resume Values/Error/Page with Continue; submit EOF to end the session.
The evaluator itself is not yieldable; user-created child coroutines retain normal
Lua yield/resume behavior. Driver events have a private identity, separate from user
values. Overlapping sessions in one VM are rejected. Finish a session before creating
another. Abandoning a suspended session requires a fresh Runtime. This includes an error
return from terminal::run after it has created its session, such as a startup-file
error; use a fresh Runtime when retrying.

`Event::Page(String)` carries already formatted text. Hosts may display it in their
own UI or write it directly; constructing a Runtime/Session never launches a pager.
The terminal frontend chooses a `presentation::Pager`, whose `show` method writes
to the child's stdin, closes the pipe, waits for exit, and returns its status. The
caller owns the choice to launch it and the plain-output fallback. Standalone
`repl.page` calls from scripts print through Lua's ordinary stdout.

`presentation::ExternalEditor` parses the editor command and runs it against an
`EditorDraft`, returning its exit status without evaluating anything. `EditorDraft`
provides create/read/save/path/discard; Drop intentionally leaves a recoverable
file. Hosts own when to review/submit the contents and when to discard the file.
The terminal supplies `,edit` commands directly at Read events, without reentering
the evaluator through a native callback.

`Event::Error` carries `kind`, a concise `message`, and a structured `Diagnostic`
with optional `SourceLocation`, stack frames, and notes. Hosts can render these
themselves or call `diagnostic.render(kind, message, color)`. Script parse,
compile, and runtime failures return an `mlua::Error` containing a
`DiagnosticError` (available through `downcast_ref`); interruptions retain their
separate `Interrupted` identity. `Session::check_source` parses a file without
evaluating it and returns an optional structured diagnostic.

This development build runs trusted code. Lua::new() excludes the debug library
and native C module loading; it still exposes filesystem and process operations.
Native Rust/C frames are not expanded into host-language stack traces.
Input-completeness probes parse but never
execute source. Completions inspect live tables using Fennel's completer, which
can invoke table metamethods. Rust objects use the explicit descriptions above.
A Lua REPL remains follow-up work.

The terminal layer owns editing, history, and rendering. Fennel owns language
parsing, session scope, macros, and language completion. The Lua helper module
owns the current extension vocabulary. Agent APIs are intentionally a future
consumer of these facilities.

The [agent plugin compatibility check](docs/agent-plugin-spike.md) records the
Lua wrapper integration blocker and a repeatable probe that makes no model calls.

## Interrupts and live output

`Runtime::interrupt_handle()` returns a cheap, thread-safe `InterruptHandle`.
Call `request()` from your application's event or signal system. It targets the
currently active runtime operation and ignores idle requests; its boolean return
means an operation was observed, not that it has stopped. Requests never carry
into a different future operation.

The runtime installs a Lua instruction-count hook and checks it every 1,000
instructions, including the session coroutine. A normal interruption becomes an
`Event::Error` with kind `Interrupted` and returns to the prompt. Cancellation is
cooperative: Lua can catch errors, and existing side effects are not rolled back.
Each expression retains normal error semantics; other buffered forms may run.
This is not a hard deadline or a resource sandbox. The runtime owns this count
hook; replacing hooks through `lua()` can disable interruption.

A native callback must participate explicitly:

```rust
let interrupt = runtime.interrupt_handle();
let callback = runtime.lua().create_function(move |_, work_items: u32| {
    for _ in 0..work_items {
        interrupt.check()?;
        // Do one bounded piece of work, with bounded I/O waits.
    }
    Ok(())
})?;
```

The `live` example supplies `(pause 5)` using this pattern, alongside periodic
heartbeats. Try typing part of an expression while events arrive, or interrupt
`(pause 30)` / `(while true)` with Ctrl-C. Blocking standard-library calls such as
`os.execute`, `io.read`, and non-cooperative Rust callbacks cannot be preempted.

The library installs no signal handlers. Unix SIGINT wiring belongs to the CLI
(and the live example); interrupted scripts exit with status 130. Embedders retain
their own signal policy. Other platforms can use the programmatic handle; their
CLI signal integration is not implemented yet. Direct calls through `lua()` do
not establish an interrupt operation; use runtime/session entry points for evaluation.

`Runtime::output()` returns a cloneable `Output` handle. A background Rust thread
can call `emit(message)` without sharing the Lua VM. The terminal frontend attaches
a sink before startup files, then routes events through the editor's external
printer. Normal script mode attaches stdout, so `(repl.emit ...)` also works in
scripts. Ordinary `print`, `io.write`, and host `println!` retain their direct
stdio behavior; use the output handle for background events that should preserve
editor input.

The output queue holds 128 lines and accepts at most 64 KiB per input message.
`emit` does not wait for terminal I/O. It returns `WouldBlock` when full,
`NotConnected` when detached, and `BrokenPipe` after a writer stops. Successful
emission acknowledges queue admission, not display or persistence. The producer
chooses whether to drop, retry, count, or retain an unsuccessful emission.

Embedders can attach a custom sink with `output.attach(writer)` or stdout with
`output.attach_stdout()`. Retain the returned `OutputConnection`; only one sink
may be attached. Closing it stops admission, drains the queue to the writer,
and joins the worker. Writers must eventually return; a blocked external writer
can delay shutdown. An explicit `close()` reports writer failures; Drop performs
cleanup without reporting them. The terminal drops its editor before joining its
printer worker so an in-flight print cannot retain the reader indefinitely.
During shutdown, remaining producer-queue messages use stdout directly; a printer
disconnection is expected during that transition. Messages already accepted by
the editor but not rendered when it exits can be discarded. Retain application
events separately when they need to be durable.

## Validation

```sh
cargo test --offline --locked
cargo clippy --offline --locked --all-targets -- -D warnings
cargo fmt --check
cargo build --offline --locked --all-targets
python3 tests/terminal_pty.py
python3 tests/live_pty.py
python3 tests/objects_pty.py
python3 tests/diagnostics_pty.py
python3 tests/paging_pty.py
python3 tests/editor_pty.py
python3 tests/loading_pty.py
python3 tests/discovery_pty.py
python3 tests/rendering_pty.py
python3 tests/embedding_pty.py
python3 tests/runner_pty.py
python3 tests/resolution_pty.py
```

Rust tests cover runtime bindings, completion, parser probes, extensions,
inspection, bounded result retention, session ownership, input cancellation,
startup scope/order/errors, both script languages and arguments, error recovery,
EOF, Unicode, and color. The Unix PTY checks exercise actual editing, Tab, Ctrl-C, multiline paste,
history across process restarts, execution interruption, native callback
cancellation, background output while typing, shutdown with output in flight,
and Rust object member completion/help/inspection. Object tests also check
discovery during exclusive Rust borrows, getter-free metadata lookup, live state,
type registration failures, consumed userdata, and Lua/Fennel script access.
Diagnostic tests cover exact input/file coordinates, multiline continuations,
Unicode/tab alignment, retained definitions, native callback errors, failing
error printers, imported modules, both script languages, and error recovery.
Macro error handling is checked without exposing the Lua debug library.
Paging tests cover live references and metadata, result numbering, quoted argv,
shell operators as literal arguments, a real system `less` when available,
early pipe closure, Ctrl-C, child reaping, terminal restoration, launch/configuration
failures, plain script/startup/piped output, and background output after paging.
Editor tests cover private persistent drafts, atomic replacement, explicit review,
fresh/previous/recovered inputs, live locals/macros/Rust objects, code errors and
partial effects, incomplete buffers, process failures and Ctrl-C, invalid UTF-8,
argv/precedence, child reaping, terminal restoration, background output, and system
Vim when available.
Loading tests cover Lua/Fennel module replacement, old aliases/results/docs,
completion after reload, cache restoration, interruption, missing/false/function/
recursive modules, registered-extension guards, independent file chunks and
return arity, preserved script diagnostics, global refresh, startup tools/macros,
quoted Unicode paths, incomplete files, partial effects, and plain piped loading.
Discovery tests exercise source aliases/Unicode, snapshot versioning after reload
and deletion, expired/unavailable/native/location-only results, bounded excerpts
and search, source byte display, raw paths, hostile table metamethods, getter-free
Rust metadata during exclusive borrows, macro/form distinction, and terminal paging.
Rendering tests cover VM-local atomic preferences, Unicode length/depth omissions,
large/cyclic tables, native custom views, byte strings, nil/false/arity and live
result identity/expiry, nested Rust summaries without extra snapshots, startup
preferences, real pager capture, terminal recovery/completion, scripts and pipes.
Embedding checks run the documented file-summary/host examples from an isolated cwd,
including empty/Unicode inputs, missing-file diagnostics, false/zero return values,
live script exports, completion/help/source, editor review, paging and module reload.
Runner tests exercise inline/stdin/file selection and language overrides, arguments,
program stdin, byte strings, empty programs, complete-chunk failures, live Rust API
returns, diagnostic labels/coordinates, and cancellation. The runner PTY suite
executes real extensionless shebangs and checks terminal EOF, cancellation before
EOF, program input for inline code, and Unix SIGINT during both source languages.
Resolution tests cover script-local Lua/Fennel and macro imports, package modules,
transitive imports/child coroutines, language precedence, host/cwd fallback,
cache/preload behavior, paths containing Unicode/`;`/`?`, symlink targets, cleanup
on errors/interruption, module source snapshots/diagnostics, and real executable
and embedded terminal use from a separate cwd.

## Vendor provenance

Unchanged official compiler:
<https://fennel-lang.org/downloads/fennel-1.6.1.lua>.
SHA-256: `c3d45602041e7d8ef8a212563573df040c48a85c648a29fb4597ebed4bc38ec2`.
This records retrieved bytes; no signature verification is claimed. Its MIT
license is retained in vendor/FENNEL-LICENSE from upstream tag 1.6.1.

References: [Fennel API](https://github.com/bakpakin/Fennel/blob/1.6.1/api.md),
[mlua](https://docs.rs/mlua/0.12.2/mlua/),
[rustyline](https://docs.rs/rustyline/19.0.0/rustyline/).
