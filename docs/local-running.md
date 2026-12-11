# Build and run locally

> This build guide and its notice inventory describe the archived Fennel runner. For the current Luau executable and its packaging gaps, see the [local Luau runner rehearsal](runtime-qualification.md#installed-runner-and-relocated-apps).

The [end-to-end quickstart](quickstart.md) stages a private local executable and
the exact application files it uses, then runs scripts, live values, tasks, an
optional prepared library and compiled tools outside this checkout. The reference
below explains build and runner behavior in more detail.

Fino remains unpublished at its existing `fennel-repl-spike` checkout path. The
Cargo package, library and executable are named `fino`. Use the checked-in
Cargo.lock and a Rust toolchain supporting
edition 2024, plus the native C build tools needed by vendored Lua. Dependencies
must already be in Cargo's cache for these offline commands; a new machine needs
an ordinary dependency fetch with network access before offline builds can work.

From the project root:

```sh
cargo build --offline --locked --release --bin fino
./target/release/fino --help
./target/release/fino --version
./target/release/fino --no-init --no-history
./target/release/fino examples/summarize.fnl README.md
```

The executable contains Fennel 1.6.1, Lua 5.4 and interpreter support modules.
No companion fennel.lua or Lua installation is required. To keep a second local
copy in a fresh `target/local` directory under this project:

<!-- fino-local:copy -->
```sh
(
set -eu
test -x target/release/fino
mkdir target/local
mkdir target/local/bin
cp target/release/fino target/local/bin/fino
cp vendor/FENNEL-LICENSE target/local/FENNEL-LICENSE
cp vendor/argparse/LICENSE target/local/ARGPARSE-LICENSE
cp vendor/lunajson/LICENSE target/local/LUNAJSON-LICENSE
cp vendor/tinytoml/LICENSE target/local/TINYTOML-LICENSE
)
```

An existing destination, including a broken symlink, causes the block to fail.
Copy failures retain earlier files for inspection. Inspect a retained directory,
then move it aside before retrying. Run the staged executable with
`./target/local/bin/fino --no-init --no-history`.

These notices accompany the four vendored Fennel/Lua source libraries embedded by the
current loaders. Preserve their canonical bytes alongside the executable.

| Embedded source | Loader | Copied notice |
| --- | --- | --- |
| vendor/fennel-1.6.1.lua | src/runtime.rs | FENNEL-LICENSE from vendor/FENNEL-LICENSE |
| vendor/argparse/argparse.lua | src/cli.rs | ARGPARSE-LICENSE from vendor/argparse/LICENSE |
| vendor/lunajson/decoder.lua and encoder.lua | src/json.rs | LUNAJSON-LICENSE from vendor/lunajson/LICENSE |
| vendor/tinytoml/compat/tinytoml.lua | src/toml_codec.rs | TINYTOML-LICENSE from vendor/tinytoml/LICENSE |

Project licensing and distribution review for embedded Lua and Rust dependencies
remain separate release decisions. Optional project libraries have their own
explicit dependency/notice delivery trees.

The copy works outside the source directory too. Interpreter/CLI support needs
no companion implementation file; retain the included third-party notices.
User scripts, startup files and required application modules remain ordinary
files; copying the executable does not bundle them. File scripts search sibling
Lua/Fennel modules (and macro imports)
beside the resolved script target first, then use normal host search paths/cwd.
This does not change the process directory: relative data-file I/O and project
`.repl.fnl` remain cwd-based. Inline/stdin sources have no automatic file root.
Use absolute script paths when launching from another directory. See
[script-local modules](runtime-reference.md#script-local-modules) for precedence, symlinks
and cache/scope rules. Automatic user init/history locations
still follow the documented XDG/HOME policy; `--no-init --no-history` gives an
unconfigured interactive session. The script stage always skips REPL startup files;
with `-i`, the following REPL loads them after script returns are made available.

An optional shebang for executable Fennel files, including extensionless files, is:

```text
#!/usr/bin/env fino
```

That requires the binary on your own PATH and an executable source file. Use
`#!/usr/bin/env -S fino --language lua` for extensionless Lua files
on hosts supporting `env -S`. `.fnl`/extensionless files default to Fennel; `.lua`
files default to Lua. `--language fennel|lua` before the source overrides suffixes.
The runner does not inspect shebang text to guess a language.

`-e CODE` executes inline Fennel; `-` reads a complete Fennel script from stdin
until EOF. Both accept the language override. File/inline modes preserve program
stdin; stdin-source mode consumes it. All tokens after the selected file, `-`, or
inline code are script arguments, including `--help`. `-- FILE` handles a
dash-prefixed filename; `./-` names a literal file called `-`. Piped input without
a source selector stays a REPL session with form-by-form recovery, not a batch
chunk. See the [script reference](runtime-reference.md#scripts) for arguments and labels.

`--check` before a source compiles it without calling its runtime body. It supports
files, `-`, `-e CODE` and `--language`; success exits 0, syntax/compile errors exit 1
with source diagnostics, and Unix compilation interruption exits 130. It requires
a source and rejects `-i`. Startup/history are skipped. Fennel macro imports and
other compile-time code still execute and may produce effects/output; ordinary
runtime dependencies are not recursively checked. See
[check mode](runtime-reference.md#check-a-script-without-running-its-body) for the boundary.

On Unix, `fino --compile script.fnl > script.lua` emits Lua source;
`--compile -` and `--compile -e CODE` accept stdin/inline Fennel too. This mode always
reads Fennel regardless of suffix, requires a source, and rejects `-i`, `--check`
and `--language lua`. Compiler messages go to stderr and stdout receives only the
finished Lua, with no runtime-body/startup execution. Compile-time code still runs.
Output is Lua 5.4-compatible source, with runtime requires/host helpers remaining
dependencies; module paths are not bundled or rewritten. Keep modules beside the
compiled file or configure paths when relocating it. The CLI stdout-isolation
implementation requires Unix; embedding compiler APIs leave streams host-owned.
See [compile mode](runtime-reference.md#compile-fennel-to-lua) for details.

Use `--compile -o script.lua script.fnl` to write directly, or
`--compile --output script.lua -e CODE` for inline source. Output options go before
the source and require `--compile`; `-o -` selects stdout. Named output is staged
beside the destination and atomically replaces it after compilation and writing
succeed, preserving the old file on compile/interruption/staging errors. Existing
permission bits are kept; new files are private (0600 subject to umask on Unix). Parent directories
must exist. Read-only files, final symlinks/special targets and input aliases are
rejected; nothing is printed to stdout on a successful file commit.

Use `-i` before the source to run then enter the Fennel REPL in the same VM:
`fino -i script.fnl`. `workspace` holds the first return (nil for no
returns), and `script-results` holds all returns with an exact `.n` count. Normal
startup/history options apply to the following REPL; failures/interruption exit
without a prompt. `-i` after the source is a script argument. With `-i -`, terminal
Ctrl-D completes source collection and new input reaches the prompt; a pipe remains
at EOF and ends the session. Loaded modules remain cached, but the automatic file
root ends at script return. See the [handoff details](runtime-reference.md#run-a-script-then-inspect-it).

Functions defined directly in executed Fennel scripts retain their argument lists
and docstrings for `(h workspace.helper)`, including aliases, returned closures
and macro-generated functions. The same applies to inline/stdin source and
embedding `Runtime::run_file`/`run_source`. Metadata stays with the actual function
value after the script file changes or disappears; help/search do not invoke it.
Private chunk bindings stay private. Lua comments are not inferred as docstrings;
explicit `repl.doc` registration still works. `--check` does not execute definitions,
and `--compile` continues emitting Lua without an added Fennel metadata dependency.

The CLI does not print returned script values. Explicit stdout is available to
shell pipelines; diagnostics go to stderr. Normal success exits 0, script failures
exit 1, and interrupted scripts on Unix exit 130. Trusted scripts can also choose
process exit themselves. Informational CLI output (`--help`, `--version`, `--tasks` and
`--task-help`) stops quietly with status 0 when its reader closes the pipe;
other write failures exit 1. Diagnostics are best effort if stderr is also closed.
Compiler artifact writes retain their error/status-1 contract on a closed pipe.
Native Lua I/O keeps Lua's behavior: check `io.write`/`io.flush` results when
delivery matters; ignored errors and buffered output are not automatically
reported as failed scripts. Pager/background output has separate handling;
these informational CLI rules do not change embedding-host stdio or script I/O.

## Verification and actual platform coverage

The complete acceptance commands are in [ROADMAP.md](../ROADMAP.md), with exact
newly executed evidence in [progress.md](progress.md). Run the tests, Clippy,
formatting and all-target build before the Python terminal suites. The suites use
Python's standard library and real Unix PTYs; pager/editor fixtures do not need
external Python packages. System less/Vim checks also run when those programs
are installed. No provider or wrapper compatibility probe is needed.

R6 validates a fresh target-directory release build, copying just that executable
to an isolated directory, running from outside the project, and running the public
examples. Recorded platform: macOS arm64, Rust/Cargo 1.99.0. This does not establish
Windows, Linux, cross-compilation, static linking, or compatibility with different
OS versions/CPU architectures. Unix signal/termios behavior has actual coverage;
other platforms and non-Unix CLI signal wiring remain unverified.
The onboarding fixture additionally records a fresh release build's size and
successive tiny-script launch timings; exact local observations and limitations
are in the current [progress checkpoint](progress.md). These are not a general
performance or binary-portability promise.
