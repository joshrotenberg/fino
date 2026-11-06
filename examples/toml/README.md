# Editable TOML workspace

Run from the Fino checkout (use absolute script/project paths from elsewhere):

```sh
fino examples/toml/inspect.fnl examples/toml/sample.toml
fino --project examples/toml --task inspect examples/toml/sample.toml
fino --project examples/toml/fennel --task inspect examples/toml/sample.toml
fino -i examples/toml/inspect.fnl examples/toml/sample.toml
```

Successful script/task calls return the workspace without printing. Filenames
are literal positional arguments, including `--help` and `-`; these are not
options or stdin aliases for this example. Relative data paths use the caller's
cwd. Module imports use the script/project roots. The nested Fennel config keeps
the two project formats in separate directories, avoiding discovery ambiguity.

At the prompt:

```fennel
(h workspace.encode)
(s workspace.encode)
(i workspace.value.when)
(set workspace.value.name "edited")
(set workspace.value.when.text "2020-02-29")
(workspace.encode)
```

The original date-looking `workspace.value.text` stays a string. Empty arrays and
objects keep their kinds. `workspace.encode` always reads the current
`workspace.value`, including replacement tables and invalid edits. It returns
exactly `text,nil` or `nil,failure`, without rereading or writing files. No save,
automatic reload or comment/order preservation is provided.

The reusable module exports ordinary `read(path)` and `run(path)` functions.
`read` requires exactly one nonempty string and returns `workspace,nil` or
`nil,failure`. Expected file failures have `kind="read"`, `operation` (open/read/
close), the literal `path`, native `message`, and optional native `code`. Codec
failures retain their decode kind/message/optional line and add `path`.
`run` is the script/task presentation wrapper: it returns one workspace or raises
an expected failure with its path/message, giving the CLI status 1. Usage mistakes
raise before file I/O; unexpected exceptions retain their original value.

The reader opens in binary mode, reads at most 16 MiB plus one byte to detect
oversize input, and attempts close before codec loading/decoding. Empty files are
empty TOML documents. Read exceptions remain primary even if close also throws;
otherwise unexpected close exceptions propagate. Expected read errors remain
primary over expected close errors, retaining secondary `close-message` and
`close-code` fields. A close failure prevents decoding. Earlier external effects
are not rolled back. Blocking native I/O is not made asynchronously cancellable;
the native interruption fixture exercises cancellation returned into Lua.

Importing `toml_tools` doesn't initialize the codec or read data. Static TOML task
queries stay static. Fennel task queries evaluate their explicit config setup,
which defers tools/codec loading to the ordinary task function body. The runtime's
normal module cache applies; no implicit reload happens.

The [public codec contracts](../../docs/toml.md) document numeric, temporal, UTF-8
and resource limits. This consumer slice has script/task/live REPL/embedding checks;
compiled/relocated and copied-executable delivery acceptance follows separately.
