# Example programs in the repository

These programs are in the Fino checkout. Run the commands from its root. Some of them also need Cargo, because they show the same Luau file in a Rust program.

## Read lines from the CLI and from Rust

Import `@fino/fs` and call `fs.read(ctx, path)` for the whole file as one byte string, or `fs.read_lines(ctx, path)` for its lines. `read_lines` returns a dense Luau array of strings. It preserves blank lines and file bytes, treats LF and CRLF as line endings, and returns an empty array for an empty file. It reads the whole file through `ctx.fs.read`. The CLI supplies a disk provider. An embedder can construct a provider with `fino::filesystem` or supply its own table with the same shape. The `@fino/fs-types` import provides the Luau types used to check this contract. Both import names are reserved for Fino's shipped modules. [Fino implementation](../../crates/fino/stdlib/fs.luau) · [Luau types](../../crates/fino/stdlib/fs-types.luau) · [Rust example](../../crates/fino/examples/embed_read_lines.rs)

<!-- sample: checkout -->

```sh
script=crates/fino/examples/read-lines/main.luau
notes=$(mktemp)
printf 'alpha\r\n\nbeta\n' > "$notes"
fino check "$script"
fino "$script" "$notes"
cargo run --locked --example embed_read_lines
```

<!-- sample: output -->

```text
alpha||beta
alpha||beta
```

The two lines come from the CLI and from Rust. The Rust example serves the bytes from memory. The checker follows the imports and checks the call without reading the input file. The provider accepts UTF-8 paths and reports read failures with the path.

Build a standalone executable with `fino build "$script" -o read-lines` or add `--bytecode`. The runner ships the standard-library sources and includes the example's imported modules in either bundle format. The relocated executable needs the input file at runtime. Start it with `FINO_REPL=1 ./read-lines "$notes"` and use `:source module.read_lines` to see the shipped Luau definition.

## Summarize a directory

The file-summary task imports `@fino/fs` to list entries and `@fino/path` to join a directory with each filename. It reports bytes, LF-delimited lines, and ASCII-whitespace-separated words. Directory mode takes one directory and summarizes its immediate regular files in filename order. It skips entries listed as subdirectories or symlinks. It opens the selected paths after listing them. For explicit files in argument order, use the named `report` task. [Luau script](../../crates/fino/examples/file-summary/main.luau)

<!-- sample: checkout -->

```sh
data=$(mktemp -d)
printf 'one two\n' > "$data/notes.txt"
printf 'three' > "$data/more.txt"
script=crates/fino/examples/file-summary/main.luau
fino check "$script"
fino "$script" "$data"
cargo run --quiet --locked --example embed_file_summary -- "$data"
fino task "$script" report "$data/notes.txt"
```

<!-- sample: output -->

```text
...
TOTAL: 13 bytes, 2 lines, 3 words
...
TOTAL: 13 bytes, 2 lines, 3 words
...
```

Both directory runs print the same rows and the same total. The Rust host supplies `ctx.fs`, `ctx.path`, and a checked `ctx.io.write_line` callback. `fs.list` returns a sorted array of tables with `name` and `kind` fields. `path.join` follows the host OS's path rules, including replacing the base when the second path is absolute. Paths and directory entry names must be UTF-8. [Rust host](../../crates/fino/examples/embed_file_summary.rs)

Start with `-i` to inspect the returned report. After editing a row, call `workspace.refresh()` to recompute totals from the same in-memory rows. `workspace.format()` returns the current text report.

## Summarize files recursively

`fs.glob(ctx, directory, pattern)` returns matching regular file paths in lexical order. Match against paths relative to `directory` using `/` between components. `*`, `?`, and character classes match within a component. A whole `**` component spans any number of directories. Matching is case-sensitive and includes dotfiles. The disk provider skips non-UTF-8 names and entries reported as symlinks below the starting directory. It returns paths joined to the supplied directory in the host OS's format. An unmatched pattern produces an empty array. [Filesystem types](../../crates/fino/stdlib/fs-types.luau)

<!-- sample: checkout -->

```sh
data=$(mktemp -d)
mkdir -p "$data/notes/drafts"
printf 'one two\n' > "$data/notes.txt"
printf 'three' > "$data/notes/drafts/more.txt"
printf 'ignored' > "$data/notes/drafts/skip.csv"
fino task crates/fino/examples/file-summary/main.luau glob "$data" '**/*.txt'
fino crates/fino/examples/file-summary/report.luau "$data" '**/*.txt'
```

<!-- sample: output -->

```text
...
TOTAL: 13 bytes, 2 lines, 3 words
...
TOTAL: 13 bytes, 2 lines, 3 words
```

Both entries use the same report code and print the same two file rows and the same total. A Rust host can run either entry with `fino::disk_filesystem` or supply a `ctx.fs.glob` provider that returns file paths. [Named task](../../crates/fino/examples/file-summary/main.luau) · [Luau script](../../crates/fino/examples/file-summary/report.luau) · [CLI and embedding tests](../../crates/fino/tests/file_summary.rs)

## Write the file summary as CSV

<!-- sample: checkout -->

```sh
data=$(mktemp -d)
mkdir "$data/notes"
printf 'one two\n' > "$data/first, draft.txt"
printf 'three' > "$data/notes/more.txt"
fino task crates/fino/examples/file-summary/main.luau csv "$data" '**/*.txt' > "$data/task.csv"
fino crates/fino/examples/file-summary/report.luau --csv "$data" '**/*.txt' > "$data/script.csv"
cmp "$data/task.csv" "$data/script.csv"
```

Both entries write `file, bytes, lines, words` columns, the sorted file rows, and a final `TOTAL` row. They use `io.write` to send the complete CSV document to stdout. A Rust host can supply a `ctx.io.write` callback to capture the same bytes. [Named task](../../crates/fino/examples/file-summary/main.luau) · [Luau script](../../crates/fino/examples/file-summary/report.luau) · [CLI and embedding tests](../../crates/fino/tests/file_summary.rs)

## Report Git status

The Git status example uses `@fino/process`, parses Git porcelain, and groups entries by directory. The workspace holds raw paths, and the report percent-escapes bytes such as spaces, newlines, and literal `%` characters so each row occupies one line. [Luau entry](../../crates/fino/examples/git-status/report.luau) · [Git porcelain v2 format](https://git-scm.com/docs/git-status#_porcelain_format_version_2)

On Unix with Git on `PATH`, pass a repository directory to the default entry or the `status` task. With no directory argument, the report uses the current working directory.

<!-- before
git init --quiet .
-->
<!-- sample: checkout -->

```sh
script=crates/fino/examples/git-status/report.luau
fino check "$script"
fino task "$script" status .
fino -i "$script" .
```

`run(ctx, argv, options)` from `@fino/process` delegates to the process provider in `ctx`. Its options include working directory, environment overrides, byte input, stream modes, a capture limit, and a deadline. Captured output is a byte string. An inherited stream has no output field in the result. A nonzero child exit is a result with an exit status. Failures such as inability to start the child raise an error. The standard process provider runs on Unix. [Process module and types](../../crates/fino/stdlib/process.luau)

In the REPL, `workspace.format()` formats the current rows. `workspace.refresh()` reruns Git and updates the same workspace table after the command and parser succeed. A Rust host can load the same entry into its own VM and supply `ctx.process.run` and `ctx.io.write_line`. The integration tests exercise the standard process provider and a replay of its recorded response. [CLI and embedding tests](../../crates/fino/tests/git_status.rs)

If Git is still running when you press **Ctrl-C**, the REPL cancels the command and returns to the prompt. You can format the previous report or call `workspace.refresh()` again. The interrupted refresh test checks that Git has exited, the previous groups and user-added fields survive, and a later refresh picks up a new file. [REPL integration test](../../crates/fino/tests/git_status.rs)

## Stream a command with a deadline

Set `stdout` or `stderr` to `"inherit"` to send that stream directly to the host's OS descriptor as the child writes. Each stream defaults to `"capture"`. The Luau task runs a shell command with a deadline, then the dependent task reports completion. [Luau script](../../crates/fino/examples/process-deadline/stream.luau)

<!-- sample: checkout -->

```sh
cd crates/fino/examples/process-deadline
fino tasks run stream
```

<!-- sample: output -->

```text
luau started
luau finished
chain finished
```

The child prints its start lines, waits a second, and prints its finish line before the next task. With a shorter deadline, the start lines still arrive live. The deadline stops that task and the command exits with status 1 before the completion task runs.

<!-- sample: same-directory fails=1 -->

```sh
FINO_DEMO_TIMEOUT=0.2 fino tasks run stream
```

<!-- sample: stderr -->

```text
luau stderr
project task "luau"
ctx.process.run: timeout: exceeded 0.2 s deadline
stack traceback:
...
```

`timeout` is an optional finite number of seconds greater than 0. Fractions work. The monotonic clock starts after spawn and includes capture draining. Fino checks for completion when each poll wakes before testing the deadline. On expiry, Fino kills the child's process group and reaps the direct child before raising a `ProcessError` with kind `"timeout"`, or before returning the output so far with `on_limit = "return"`. That includes background programs whose direct child has already ended. Every other failed call stops them too. A call whose program ends within its limits leaves them running. A Rust embedder can read the partial captured bytes with `ProcessError::partial_output()`. The wall time includes spawn and OS cleanup. [Live streaming and cleanup tests](../../crates/fino/tests/unix_process.rs)

## Build and move line-total

From a release build, try line-total with the runner and inputs copied outside the checkout. A runner built with `--profile dist` (in `target/dist`) is a third smaller, and so is each executable it builds.

<!-- sample: checkout -->

```sh
cargo build --release --locked
demo=$(mktemp -d)
cp target/release/fino "$demo/fino"
cp -R crates/fino/examples/line-total "$demo/source"
cd "$demo"
./fino build source/main.luau -o line-total
./fino build --bytecode source/main.luau -o line-total-bytecode
mkdir apps
mv line-total line-total-bytecode apps/
mv source source.saved
cd apps
./line-total coffee
./line-total-bytecode coffee
```

<!-- sample: output -->

```text
coffee 18.00
coffee 18.00
```

The recipient needs only the executable for line-total. Scripts that invoke external programs still need those programs at runtime. The standalone app passes every argument to the script, such as `--help` and `task`. With `FINO_REPL=1` in its environment it enters the live REPL after the script runs. Rebuild after saving changes to the source files.

Start either executable with `FINO_REPL=1` in the same directory. The default build carries the original Luau source even after the build directory is removed.

<!-- sample: transcript same-directory -->

```text
$ FINO_REPL=1 ./line-total coffee
coffee 18.00
fino=> :help refresh
refresh (1 parameter)
main.luau:5
fino=> :source refresh
main.luau:5
local function refresh(row: rows.Row): rows.Row
    return rows.discount(10, row)
end
```

In `line-total-bytecode`, `:help refresh` prints the same two lines. `:source refresh` reports that the build has no source.

Use `fino check FILE` for static type diagnostics before building. Packaging runs in the installed Fino runner. [Local install and relocation rehearsal](../runtime-qualification.md#installed-runner-and-relocated-apps)
