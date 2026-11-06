# Editable TOML workspace

With fino on PATH, run from the checkout (use absolute script/project paths
from elsewhere, or use ./target/debug/fino for a local build):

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
and resource limits. Source/live interaction and delivery are checked separately
by toml_workspace_pty.py and toml_delivery_pty.py.


## Explicit ordinary-Lua delivery

Compile only the consumer module/script:

```sh
fino --compile -o ARTIFACT/toml_tools.lua examples/toml/toml_tools.fnl
fino --compile -o ARTIFACT/inspect.lua examples/toml/inspect.fnl
```

Create the artifact/parent directories explicitly first. The compiler does not
create missing parents or bundle dependencies. Include this complete tree:

```text
ARTIFACT/
  inspect.lua                  # generated consumer script
  toml_tools.lua               # generated ordinary module
  fino/toml.lua                # copy lua/fino/toml.lua
  fino/_tinytoml.lua            # copy vendor/tinytoml/compat/tinytoml.lua
  vendor/tinytoml/              # entire original + compatibility tree, unchanged
```

The vendor tree includes the MIT LICENSE, original source/README/rockspec/test
harnesses/manifest, and compatibility source/README/manifest/cumulative patch.
Keep it alongside generated artifacts; the loader uses the two files in fino/.
The duplicate derived engine is byte-identical and its hash matches the manifest.
Git/patch tools are development/provenance tools, not Lua runtime dependencies.
Do not compile a project manifest into a new Lua project format.

For ordinary Lua, point LUA_PATH (and the applicable versioned LUA_PATH variable)
at the absolute `ARTIFACT/?.lua` path. Then `lua ARTIFACT/inspect.lua FILE` runs
silently, or `require("toml_tools").read(FILE)` returns an editable workspace.
Native signed-int64 Lua with standard UTF-8 support is required; Lua 5.4 in Fino
and ordinary Lua 5.5 were qualified here. No Fennel compiler/runtime or native
module is required by these compiled consumer files. A copied Fino binary embeds
the codec; external ordinary Lua requires the explicit module/license tree above.

The delivery fixture relocates only temporary artifacts, removes only temporary
copied source examples, excludes ambient/native/checkout Lua paths and checks
source-free consumer execution, independent TOML decoding and compiled -i identity.
It also checks copied-executable script/task/query/check/compile behavior and two
real Ctrl-C/recovery rounds inside the numeric serializer under both protected
calls. That signal fixture exercises running Lua code, not blocked native file I/O.
