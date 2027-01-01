# Project tasks

A `fino.toml` file gives the scripts of a project short names, descriptions and dependencies.

## Name a task

<!-- sample: file=fino.toml -->

```toml
version = 1

[tasks.hello]
description = "Greet someone."
file = "hello.luau"

[tasks.all]
description = "Run everything."
depends = ["hello"]
```

A task runs a script with `ctx` and the arguments after the task name.

<!-- sample: file=hello.luau -->

```luau
--!strict
local host = require("@fino/host")
local _ctx, argv = host.arguments(...)
print("hello, " .. (argv[1] or "world"))
```

```sh
fino tasks
fino tasks run hello Ada
```

<!-- sample: output -->

```text
all	Run everything.
hello	Greet someone.
hello, Ada
```

## Run project tasks

Fino searches from the current directory up for the nearest `fino.toml`. Run `fino tasks` to list names and descriptions in lexical order. Each task occupies one line, with line breaks and control characters in descriptions escaped. Listing reads the manifest without opening task files or creating a Luau VM. [Example manifest](../../crates/fino/examples/project-tasks/fino.toml)

<!-- sample: checkout -->

```sh
cd crates/fino/examples/project-tasks
fino tasks
fino tasks run report --help -- "two words"
```

<!-- sample: output -->

```text
...
--help|--|two words
```

The example's `report` task runs a check script, a line-count task, and then its own Luau function. The count also depends on the check, so the run exercises a shared dependency. The final line shows the literal arguments. [Luau script](../../crates/fino/examples/project-tasks/verify.luau) · [Module tasks](../../crates/fino/examples/project-tasks/report.luau)

A sole `--help` or `-h` after `tasks run` or `tasks watch` prints command usage. To select a task with either name, put `--` before the action, as in `fino tasks -- run --help` or `fino tasks -- watch -h`. With `fino tasks run -- --help`, the selected task is `--` and its first argument is `--help`. Fino passes every argument after the selected name to the task literally.

<!-- sample: file=example/fino.toml -->

```toml
version = 1

[tasks.report]
description = "Run the check and line count, then report."
file = "report.luau"
task = "finish"
depends = ["check", "count"]
```

Fino resolves `file` relative to the manifest directory. Use trusted project files. Paths may include parent components, and Fino rejects absolute paths. A file can be a [script](scripts.md#scripts) or a module. A module runs its `main` by default. Set `task` to select an export from its `tasks` table. A task with dependencies can omit `file` to act as a group.

Fino resolves the selected dependency graph before running any code. It reports missing dependencies and cycles, runs dependencies in the order they are declared, and runs each task once per invocation. Tasks share one VM and host context, but a task that runs a `.luau` file without a `task` key starts the file again and shares no state with other uses of it, so keep shared state in a separate module that the files require. Tasks start from the manifest directory, and stop at the first raised error. Only the selected task gets the literal command-line arguments. Dependencies get an empty array, and groups take no arguments. [Integration tests](../../crates/fino/tests/project_tasks.rs)

### End a task early

A task that calls [`process.exit`](errors.md#exit-with-a-status) with status 0 is complete, and the run continues with the next task. Another status ends the run with that status.

### Watch a task

<!-- sample: same-directory background wait="--help|--|two words" -->

```sh
fino tasks watch report --help -- "two words"
```

`fino tasks watch` validates the manifest and task graph, then runs the task immediately. It watches the selected manifest and source files with extensions `.luau`, `.lua` and `.taro` under the manifest directory. Save a watched source such as `verify.luau` or the manifest to rerun the graph after editing an external task file. Edits during a run are coalesced, and each run rereads the manifest and starts a fresh VM so imports reflect the current files. Once watching starts, an invalid manifest or a task failure prints a diagnostic and waits for the next edit. On Unix, press Ctrl-C to stop watching and cancel an active run.

Keep generated source files outside the project directory to prevent builds from triggering themselves. After moving a directory, save a source file or the manifest to trigger a rebuild if the watcher reports only the directory change.

[Watch a project task and recover from an error](../project-task-watch.md)

## Compose named tasks

A module can hold several entry points in a `tasks` table. `fino task FILE NAME` runs one of them without a manifest. The file itself is loaded as a module, so its `...` is empty and the function gets `ctx` and `argv`.

The toolkit task file publishes three named tasks. `files` lists the immediate regular files in one directory. `stats` summarizes explicit file paths in argument order. `report` passes the list of paths from `files` to `stats`. A standalone build runs the same composed report as its default entry. [Task file](../../crates/fino/examples/toolkit-tasks.luau)

<!-- sample: checkout -->

```sh
data=$(mktemp -d)
printf 'one two\n' > "$data/notes.txt"
printf 'three' > "$data/more.txt"
script=crates/fino/examples/toolkit-tasks.luau
fino check "$script"
fino task "$script" files "$data"
fino task "$script" stats "$data/notes.txt"
fino task "$script" report "$data"
fino "$script" "$data"
```

Each task invocation emits one JSON document. Both report forms produce totals of 13 bytes, 2 lines, and 3 words. A report for an empty directory has `"files":[]` and zero totals. Rust hosts can call the same `tasks.NAME(ctx, argv)` functions with their own providers and use the returned data directly.

The runner forwards every argument after the task name. For `stats`, names such as `--help` and `--` are literal file paths. An unknown task, a missing directory, or an unreadable file produces a stderr diagnostic and a nonzero exit status. Listing and reading finish before the task writes its JSON report. [CLI and embedding tests](../../crates/fino/tests/toolkit_tasks.rs)
