# Embedding the interpreter

> **Historical Lua/Fennel guide.** For the current Luau runtime, see
> [Embed in Rust](../README.md#embed-in-rust).

The public boundary is a Lua VM (`Runtime`), an optional Fennel session (`Session`),
and host-owned presentation/output services. It has no agent-provider dependencies.
The project is a local, unpublished Rust library and executable; a path dependency
can refer to this directory:

```toml
[dependencies]
fino = { path = "../historical-fino-checkout" }
```

Use the same compatible `mlua` version/features if your host also depends on mlua
directly. The current lockfile builds mlua 0.12.2 with vendored Lua 5.4. Fennel and
the support modules are compiled into the library with `include_str!`; no compiler
download or system Lua/Fennel installation is required at runtime.

Each Runtime lazily provides `require("fino.toml")` for general-purpose TOML data,
independent of the Rust project-manifest parser. Its ordinary functions preserve
mutable container/temporal kinds and return expected failures as data without I/O.
The [TOML workspace example](../examples/toml/README.md) can run through this same
host and return editable original values/helpers. See [codec contracts](toml.md)
for arity, type/resource limits, error identity and explicit ordinary-Lua delivery.

For static TOML project paths and ordinary-function tasks, use `Project::load` or
`Project::discover`, then `project.configure(&runtime)` before evaluating code or
admitting a session. `tasks()` reads static metadata without a VM;
`project.invoke(&runtime, name, args)` deliberately loads/calls the selected export
and returns live values. See [projects and tasks](projects.md) for path precedence,
argument/output ownership and the separation between discovery and execution.

For executable Fennel configs, `ProjectFile::select/discover` performs filesystem
selection without evaluation; `file.load_fennel(&runtime)` evaluates config setup
and validates metadata without dispatching tasks. The returned `FennelProject`
borrows its owning Runtime. Call `project.configure()` then
`project.invoke(name, args)` to dispatch its original function values; inspect
`config()`/`tasks()` without invoking them. Hosts retain signal/output ownership.
See the [Fennel loading contract](fennel-project-loading.md) and rustdoc example.
The CLI also supports Fennel projects. A separate host example leaves the
existing script-oriented embed example unchanged:

```sh
cargo run --offline --locked --example embed_project -- examples/project-fennel hello Ada
```

It accepts PROJECT TASK [ARGS...], drains config/task output on success or
failure, then admits the actual task returns to the REPL. Like embed.rs it
deliberately installs no signal handlers; the host owns that policy.

## Start with the runnable host

From the project root:

```sh
cargo run --offline --locked -- examples/summarize.fnl README.md
cargo run --offline --locked -- -i examples/summarize.fnl README.md
cargo run --offline --locked --example embed -- examples/summarize.fnl README.md
```

The first command is a standalone script. It reads the file, prints byte/line/word
counts, and returns a table the CLI leaves unprinted. The script reads the whole
file; words are runs separated by ASCII whitespace, bytes are not Unicode characters,
and lines include a nonempty final line without a trailing newline. It is a small
example rather than a streaming file utility.

Pass multiple filenames to report ordered rows and totals. The reusable module
is `examples/report/summary.fnl`; importing it doesn't start the CLI or read data.
`workspace.files` contains rows, and `workspace.refresh` recomputes totals from
those rows without rereading disk. See the [reporting walkthrough](reporting.md)
for the complete source/compiled workflow and failure behavior. The one-file
workspace and output used below remain compatible.

The second command enters the CLI REPL after running the script. The third does
the same in the example Rust host, which adds `host-version`. Both bind the first
actual return value to `workspace` and all returns to `script-results` in that VM:

Functions defined directly in executed Fennel scripts retain argument lists and
docstrings on the actual function values, including aliases/returned closures.
Hosts can use the same `repl.help` metadata as `(h workspace.helper)` without
registering those functions again or invoking them. `Runtime::run_source` shares
this for stdin/inline source. Lua comments are not inferred as documentation, and
`compile_file`/`compile_source` do not add a Fennel metadata dependency to emitted Lua.

```fennel
(host-version)
workspace.bytes
script-results.n
(workspace.describe)
(h workspace.describe)
(s workspace.describe)
(i workspace {:depth 8 :length false})
(page workspace {:depth 8 :length false})
```

Tab completes `workspace.` members and the host binding. The table and its closure
are the original values; no serialization or second VM is involved. The runtime's
`MultiValue` preserves every return, including nil and false.
`terminal::run_with_results(&runtime, options, &values)` installs the first as
`workspace` and all of them as the packed `script-results` table (indices 1..n,
field `n` for exact arity including nil holes/trailing nils). Zero returns or a nil
first return leave `workspace` nil, with a valid unqualified session local too.
These aliases are globals and session locals, seeded before startup files;
startup may deliberately redefine them. Seeding prints/numbers no results.
Script locals and macros stay private; they are not imported into
the session. `(set workspace.words 123)` affects the table that `describe` reads.
The script replaces global `arg` with its filename/arguments; those remain available
afterward. Run a file before starting a session, rather than beside a suspended one.

The example skips personal/project init files and history to make it repeatable.
Your application chooses its own `terminal::Options`; the normal CLI continues to
load its configured startup files. It installs no SIGINT handler: use the pattern
in `examples/live.rs` or integrate `InterruptHandle` into your own event system.

## Bind application capabilities

`examples/embed.rs` registers `host-version` through `Runtime::lua()` and attaches
documentation with `repl.doc`. `examples/objects.rs` is the complete userdata
example: implement ordinary mlua methods/fields, then `ReplObject` for static member
descriptions, a cheap summary and an explicit inspection snapshot. Register with
`create_object` or `register_object_type` before exposing an instance. Descriptions
advertise bindings; they do not enforce access restrictions. Avoid holding a Rust
mutable borrow while evaluating methods or taking snapshots of that object. Static
help/completion can still work during a borrow, and summary failure has a fallback.

Use tables, functions and userdata for capabilities. Keep provider-specific modules
in optional application libraries. This is trusted code: filesystem/process calls
are available, and the absence of full debug/C-module loading is not a sandbox.

`fino.process.run` captures child output by default. Its explicit `stdout` and
`stderr` `"inherit"` options use the host process's OS descriptors, bypassing any
Runtime Output sink or terminal presentation. Child output may interleave with
background events; embedders opt into that behavior. No host descriptor flags,
terminal ownership or child stdin contract is changed. See [the output contract](process-output.md).

Every Runtime also installs `fino.fs.mkdir` for explicit directory creation.
It follows native path/umask rules, returns operational failures as ordinary data,
and checks interruption around its synchronous OS call. See [directory preparation](filesystem.md)
for symlinks, caller cwd, partial effects and the reusable preparation example.

## Choose a frontend and keep one evaluator owner

Keep Runtime and all Lua handles on one evaluator thread. Only `Output` and
`InterruptHandle` are intended to cross to background threads. Calls through
`lua()` are useful for setup and bindings; arbitrary direct evaluation does not
establish the operation boundary used by runtime interruption. Do not reenter the
evaluator from a native callback. Feed new work at the frontend boundary instead.

`terminal::run(&runtime, options)` supplies the complete terminal experience:
startup files, editing/history, error presentation, output routing, external editor
review, paging, `,load`, and reload/discovery helpers. It attaches its own output
sink. `terminal::run_with_results` adds the live return bindings before running
the same frontend. The example closes/drains its temporary script sink before
calling it; use values belonging to the same Runtime and enter only after the
script succeeds. Neither frontend executes a script or installs signal handlers.

For a custom frontend, use `Runtime::session()` and obey this protocol:

| Boundary | Host action |
| --- | --- |
| Newly created session | `advance(Submission::Continue)` |
| `Event::Read { depth }` | Supply newline-terminated `Source`, `CancelInput`, or `Eof` |
| `Event::Values(values)` | Display already formatted strings, then Continue; the vector may be empty |
| `Event::Page(text)` | Present already formatted text in your UI or pager, then Continue |
| `Event::Error { kind, message, diagnostic }` | Display/recover, then Continue toward the next Read |
| `Event::Finished` | Stop advancing this session; a later session may be admitted |

Positive Read depth requests continuation. At EOF or cancellation, drain resulting
events rather than assuming the first advance finishes. For example, incomplete EOF
can report a parse error before Finished. `next_result` exposes numbering;
`recording(false)` suppresses numbered retention while feeding startup forms but
does not suppress evaluation or explicit printing. Set `filename` after the initial
Read for file input and restore `<repl>` afterward. `incomplete` and `check_source`
parse without evaluating; they are not compile/macro-execution commands.

Language failures are `Ok(Event::Error)` and normally recover in the same session.
Invalid protocol submissions are rejected before consuming input. An error from
VM resumption/decoding ends that driver. A session admitted but then abandoned is
not automatically unwound by Drop: pending user code is never executed implicitly.
Use a fresh Runtime after abandonment or `terminal::run` failure after admission.
Only one session can be admitted per VM. Keep the owning Runtime alive while its
session is used: Rust's types do not encode that lifetime, and cloned mlua values
can keep Lua state alive beyond the Runtime wrapper. Drop those handles when you
intend to release the VM.

`run_file` returns an mlua error wrapping `DiagnosticError` for structured script
parse/compile/runtime errors; use `downcast_ref` and `Diagnostic::render`, as the
embedding example does. `Interrupted` remains a distinct error identity. File I/O,
registration and driver failures need not contain a language diagnostic. Errors,
cancellation and failed reloads keep earlier effects; no transaction rollback is
implied. File runs establish a script-local require/macro root beside the resolved
file target, ahead of normal file searchers, without changing cwd or path strings.
It unwinds after return/error/interruption. Cache/preload hits still win; cached
modules and application path changes persist. Uncached imports made later by an
exported closure or the REPL use host paths, so preload dependencies during the file
run or configure `package.path` and Fennel `path`/`macro-path` for a long-lived
workspace. See [the resolution rules](runtime-reference.md#script-local-modules).

`Runtime::run_source(bytes, name, ScriptLanguage, args)` supplies the same evaluator
for code collected by your host, including stdin or inline code. It reads no input
itself, and uses `name` for source locations and `arg[0]`. It preserves actual
return arity/identity and the existing errors/interruption behavior. `run_file`
infers Fennel for extensionless paths or `.fnl`, and Lua for `.lua`;
`run_file_with_language(path, language, args)` overrides that inference. None of
these methods imports chunk locals/macros into a session or starts a Lua REPL.
Only the file methods establish the automatic root; a run_source label does not.

`Runtime::check_file(path)`, `check_file_with_language(path, language)` and
`check_source(bytes, name, language)` compile without calling the script's runtime
body. They return `Result<()>` with the same structured `DiagnosticError` or
`Interrupted` errors, install no frontend/signal handlers, read no program input,
and leave the host's `arg` unchanged. Known host globals plus the runner-provided
name `arg` are accepted by Fennel's strict compilation. File checks infer/override
the language and scope sibling macro imports just like file execution; source
labels do not establish a root. Use them outside a live session with one evaluator
owner. `Session::check_source` remains the existing parse-only diagnostic helper;
it does not expand macros or perform this whole-script compilation.

Compilation runs Fennel macros, macro imports and `eval-compiler` code, whose
effects/output and caches remain even if checking fails or is interrupted. Attach
a host output sink if that compile-time code uses `repl.emit`, and close/drain it
explicitly as for execution. Checking does not recursively validate ordinary
runtime `require` dependencies or guarantee runtime/type correctness. Repeated
checks share caches with the rest of the Runtime; use a fresh Runtime if a clean
compiler context is required. The executable's `--check` uses these APIs and never
opens a prompt.

`Runtime::compile_file(path)` and `compile_source(bytes, name)` return emitted Lua
as `Vec<u8>`, preserving exact bytes rather than making a lossy UTF-8 conversion.
Both always read Fennel. `compile_file` accepts any suffix and establishes the
resolved file's macro-import root; `compile_source` uses a diagnostic label only.
They share the Fennel checking compiler/validation/error boundary, leave `arg`
unchanged, execute no script body/startup, and read no program stdin. The generated
chunk keeps its return values and varargs; when executing it through a host,
provide the normal `arg` table yourself or use `Runtime::run_source`/`run_file`.

Compiler code still runs and shares effects/caches with the Runtime. These APIs do
not redirect stdout/stderr or attach an output sink: the host owns compiler I/O,
native bindings and output producers. They return code only after successful
compilation and validation against the embedded Lua 5.4 parser. Normal runtime
requires and host globals remain dependencies; emitted code does not carry its
original automatic file root to a new location or bundle a module tree. The Unix
executable's `--compile` wraps these APIs with process stdout isolation, then writes
the returned bytes to its saved stdout destination with a final newline, or commits
an adjacent staged file with `-o FILE`/`--output FILE`. Destination validation,
permissions and atomic replacement are executable policy; the library compiler
APIs still return bytes and make no artifact-file writes. Hosts choose their own
destination/lifecycle policy.

## Editor, reload, and presentation ownership

Try `,edit` in the embedded terminal: the returned buffer is reviewed in the prompt,
and only Enter submits it. Existing `workspace`, locals, macros and host objects
remain available. Cancelled/failed drafts retain their printed recovery paths.
`,load FILE.fnl` loads into the live session, while `repl.load_file` runs a private
chunk. `(var tools (require :examples.tools))`, an edit to that module, and
`(set tools (repl.reload :examples.tools))` demonstrate explicit rebinding; old
aliases/results keep their old values. Run that module example from the project
root, where `examples.tools` is on the default module search path.

A custom frontend can use `presentation::EditorDraft` and `ExternalEditor` directly,
at an idle Read boundary. They do not evaluate returned text. Inspect the exit
status, read/review the draft, then submit through Session. Drop intentionally
retains the draft; call `discard` only after accepting it. `Pager::show` blocks,
closes the pipe and reaps its child; the caller checks status and supplies plain
fallback on failure. These process helpers restore Unix terminal attributes but
do not decide when a process is appropriate or coordinate application output for
you. The terminal frontend supplies that coordination. Scripts and piped input
never start these processes automatically. Command settings parse quoted argv
without shell expansion; pager/editor executables are still trusted programs.

## Interrupt and shut down explicitly

An `InterruptHandle::request` observes an active operation; its true return is not
confirmation that execution stopped. It ignores idle requests, checks Lua every
1000 instructions, and requires cooperative native callbacks to call `check` during
bounded work. Blocking I/O and non-cooperative callbacks cannot be preempted. The
library owns no signals or hard deadlines; the normal CLI supplies Unix SIGINT.

`Output::emit` acknowledges admission to a bounded queue, not display or durability.
Hold one `OutputConnection`, handle full/detached/failed sinks, and keep durable logs
elsewhere. Ordinary print/io.write do not use this queue. A custom output writer
must eventually return: draining/joining cannot preempt a blocked writer.

For a custom host, a normal teardown sequence is:

1. Stop accepting new work; request interruption of active cooperative work if needed.
2. Reach Read, send EOF, and drain events until Finished. On unrecoverable driver
   failure, abandon this Runtime instead of trying to execute code to clean it up.
3. Stop/join application producers. Explicitly close any host-owned output
   connection to drain it and observe writer failures (Drop cannot report them).
4. Drop session/value handles, then the Runtime. Handle retained editor drafts
   according to your recovery policy.

`terminal::run` owns its session, editor and output connection and cleans them up
on return; your host still owns producer threads, signal registration and other
application resources. `examples/live.rs` demonstrates that separation on Unix.

For building/copying the existing executable locally, see
[local distribution](local-running.md). Connected editors, an interactive Lua
frontend, and native-module/event-loop integration remain separate deferred work.
