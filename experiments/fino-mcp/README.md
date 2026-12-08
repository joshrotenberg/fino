# Fino MCP stdio playground

The playground runner serves two read-only tools, `file_summary_lisp` and `file_summary_luau`, through the same MCP stdio connection. Each is a Fino-loadable module that exports a tool definition and a typed `run(args, ctx)` function. They share the input schema, output schema, and counting routine. [Lisp tool](tools/file-summary.clj) · [Luau tool](tools/file-summary.luau) · [Shared contract](tools/summary.luau)

## Reproduce

From this directory, build the prototype and run its stdio client.

```sh
cargo build --locked --offline
python3 verify.py
```

To configure such a client directly, use this server command. The executable is the playground runner built above.

```sh
target/debug/fino mcp serve --root /path/to/files
```

Each call takes a single filename and returns its name, byte count, line count, and word count. LF separates lines, a nonempty unterminated line counts once, and ASCII whitespace separates words. The host gives the tools only `ctx.fs.read` for regular files in the configured directory, with a 1 MiB read limit. It rejects paths with directory components and opens files without following symlinks. [Rust host](src/main.rs)

The verifier negotiates MCP over stdio, lists both tools, compares their schemas and annotations, and calls both. The test fixture includes UTF-8, CRLF, a blank line, and an unterminated last line. Both tools return the same structured result and text fallback.

```json
{"file":"notes.txt","bytes":23,"lines":3,"words":4}
```

The verifier also checks an empty file, rejects malformed arguments and reads outside the root, and checks that the server exits cleanly when the client closes stdin. [Stdio verifier](verify.py)

## Call the server from Fino Lisp or Luau

Run either client against the tools directory, using the playground runner as the server executable.

```sh
runner="$PWD/target/debug/fino"
"$runner" run clients/file-summary.clj "$runner" tools summary.luau
"$runner" run clients/file-summary.luau "$runner" tools summary.luau
```

Both scripts import `@fino/mcp`. Each opens one stdio connection with `mcp.with_stdio(ctx, options, callback)`, gets the complete tool definitions from `client.list_tools()`, and calls every discovered name with `client.call_tool(name, {file = filename})`. The scripts print the definitions and full MCP results as JSON. A tool can report `isError` in its result. A transport or protocol failure raises a script error. [Fino Lisp client](clients/file-summary.clj) · [Luau client](clients/file-summary.luau)

The playground host supplies the native transport through `ctx.mcp`. The callback owns the connection for its duration, and the host closes it on return or error. The typed Luau module uses Fino's JSON codec at the Rust boundary so empty arrays and objects keep their shape. [Module](clients/fino/mcp.luau) · [Rust transport](src/client.rs)

`python3 verify.py` also runs both scripts against the 23-byte fixture, compares the published definitions and both response forms, checks missing-file errors, and verifies that each invocation reaps its single server process even when a callback fails.

## Check the same import

The runner registers `@fino/mcp` once against `clients/fino/mcp.luau`. Both the runtime and the checker resolve that name to the same source file, including its imports and exported types. The spike builds against the Fino sources in this checkout, based on commit `287bed9`. [Host registration](src/main.rs) · [Core resolver](../../crates/fino/src/modules.rs)

```sh
target/debug/fino check clients/file-summary.clj
target/debug/fino check clients/file-summary.luau
target/debug/fino check clients/bad-call.clj
target/debug/fino check clients/bad-call.luau
```

Both file-summary clients pass. The bad examples pass `42` as the entire argument object. The Lisp diagnostic starts at line 3, column 55 and underlines both digits. Luau reports line 6, column 54 and marks the first digit. Both diagnostics say `Expected this to be 'Object', but got 'number'`. [Lisp example](clients/bad-call.clj) · [Luau example](clients/bad-call.luau)

The generic client accepts an object with string keys and values of type `unknown`. An argument object containing `file = 42` therefore passes static checking in either language. Both tools then return an MCP input-schema error at `/file` because file-summary requires a string there.

## Generate a typed tool wrapper

`generate-wrapper.luau` opens an MCP stdio connection, selects a tool by name from `tools/list`, and prints a strict Luau module. The input schema supplies the parameter fields and the output schema supplies the structured result fields. For file-summary, both languages see a required string `file` and numeric `bytes`, `lines`, and `words` in the result. The wrapper raises tool errors and checks the primitive types of successful responses before returning them. [Generator](generate-wrapper.luau) · [Generated wrapper](clients/typed/file-summary-tool.luau)

```sh
runner="$PWD/target/debug/fino"
tmp=$(mktemp)
"$runner" run generate-wrapper.luau "$runner" tools file_summary_lisp > "$tmp" &&
    mv "$tmp" clients/typed/file-summary-tool.luau
"$runner" check clients/typed/file-summary.clj
"$runner" check clients/typed/file-summary.luau
"$runner" run clients/typed/file-summary.clj "$runner" tools summary.luau
"$runner" run clients/typed/file-summary.luau "$runner" tools summary.luau
```

Run `fino check` from the playground binary on either `clients/typed/bad-field.clj` or `clients/typed/bad-field.luau`. The error points at the numeric value inside the caller's table literal. Both report `Expected this to be 'string', but got 'number'`. [Lisp call](clients/typed/bad-field.clj) · [Luau call](clients/typed/bad-field.luau)

The generator handles the playground's closed, flat records with required scalar fields. JSON Schema integers map to Luau `number`. Constraints such as `minLength` and `minimum` have no corresponding primitive Luau type. The verifier regenerates from the live schemas, checks the saved wrapper for drift, and runs both typed clients against both tool implementations.

## Take an inline command to a shebang script

Build the playground runner and put it on `PATH` for `/usr/bin/env fino` and the child MCP server. Both examples call the generated file-summary wrapper over stdio. They print the filename, bytes, lines, and words as one tab-separated row.

```sh
cargo build --locked --offline
export PATH="$PWD/target/debug:$PATH"
cd scripts
fino -e "$(tail -n +2 file-summary.fino)" ../tools summary.luau
fino --lang luau -e "$(tail -n +2 file-summary.luau)" ../tools summary.luau
./file-summary.fino ../tools summary.luau
./file-summary.luau ../tools summary.luau
```

Save the inline source verbatim after a first line of `#!/usr/bin/env fino`, use a `.fino` or `.luau` suffix, and make it executable. Direct invocation as `fino FILE [ARG ...]` uses the same runner. Inline relative imports start in the working directory. File imports start beside the script. The application receives every argument after the source or filename, including an empty argument or a literal `--`. [Fino Lisp script](scripts/file-summary.fino) · [Luau script](scripts/file-summary.luau)

In Fino Lisp the top-level bindings are `ctx` and `argv`. Luau receives the same pair through `...`. The runner prints a non-nil first result and a newline. A nil result is silent. A script can set its exit status with `ctx.set_exit_code(23)`. Unhandled errors write a diagnostic to stderr and exit 1.

Use `fino check -e SOURCE`, `fino check --lang luau -e SOURCE`, or `fino check FILE` to type-check without running. The inline source names are `<eval>.fino` and `<eval>.luau`. In a saved file the shebang counts as line 1, so the same expression moves down one line and keeps its column.

Run `python3 verify_eval.py` from the experiment directory to reproduce the comparison. It saves both bodies into a temporary directory, executes each inline, by path, and via the kernel shebang, then compares the argument vectors, stdout and stderr bytes, exit codes, and diagnostic locations. [Verifier](verify_eval.py)

## Run and save through MCP

From the experiment directory, put the playground binary on `PATH` and use this command as the stdio server in an MCP client:

```sh
export PATH="$PWD/target/debug:$PATH"
fino mcp code --workspace "$PWD/scripts"
```

This server exposes `search`, `run`, and `save` for trusted local code. Workers inherit the Fino CLI's environment and subprocess access. Relative imports start in the selected workspace, which is also where `save` writes scripts.

Call `run` with `language` (`fino` or `luau`), a UTF-8 `source` string, and an optional string array `argv`. For example, this Fino Lisp call reads an existing file through the file-summary MCP tool:

```json
{
  "language": "fino",
  "source": "(let [s (require \"./summary-cli\")] (s.run ctx (get argv 1) {:file (get argv 2)}))",
  "argv": ["../tools", "summary.luau"]
}
```

The reply contains the first returned value as JSON, CLI stdout and stderr as UTF-8 text, the exit code, and an opaque `run_id`. A script error returns an MCP tool error with diagnostics. A worker has a 30-second deadline and a 1 MiB limit for each stream and the returned JSON value.

Pass the returned ID and a filename stem to `save` on the same connection, for example `{"run_id":"<returned ID>","name":"my-summary"}`. The server writes an owner-executable `my-summary.fino` or `my-summary.luau` and returns its path. It atomically creates a new file containing `#!/usr/bin/env fino\n` and the submitted source bytes. An existing identical shebang is preserved. Run IDs last until the server exits. The saved script accepts fresh arguments, and its relative imports resolve beside it as before.

The two saved examples can be executed directly from the experiment directory:

```sh
./scripts/saved-file-summary.fino tools summary.luau
./scripts/saved-file-summary.luau tools summary.luau
python3 -B verify_code_mode.py
```

The verifier submits both file-summary bodies over one MCP connection, saves them in reverse order, checks the executable files byte for byte, and compares both direct shebang and `fino FILE` execution to the MCP results. [Verifier](verify_code_mode.py)

## Discover a callable by description

Call the code-mode MCP tool `search` with `{"query":"count bytes words lines"}`. Its `matches` array includes the import `@playground/file-summary`, the exported function `summarize`, the description, and this signature (shown here with ordinary Luau field names):

```luau
(ctx: mcp.Context, directory: string, args: { file: string })
    -> { bytes: number, file: string, lines: number, words: number }
```

Require the returned module and call its member. For example, to use the `words` field in an inline Luau run:

```luau
local api = require("@playground/file-summary")
local ctx, argv = ...
return api.summarize(ctx, argv[1], {file = argv[2]}).words
```

Supply `argv` as `[directory, filename]`, then pass the run ID to `save`. The alias resolves in the worker, checker, and CLI even when the workspace starts empty. The playground binary still loads its registered modules from the experiment checkout. [Fino Lisp script saved through discovery](scripts/discovered/file-summary.fino) · [Luau script saved through discovery](scripts/discovered/file-summary.luau)

Search ranks published bindings by the number of distinct matching keywords in their module name, member, or description. Matching ignores case, punctuation, and common connecting words. An unrelated query returns an empty list. The built-in catalog supplies file-summary. Its description and record types come from the wrapper generated from MCP `tools/list`; the local adapter supplies the `ctx` and `directory` parameters. [Catalog](src/catalog.rs) · [Adapter](scripts/summary-cli.luau)

Run `python3 -B verify_search.py` to repeat the description-only lookup, build both word-count clients from the match, and check, run, and save them. Each saved CLI is exercised on a second input from outside the workspace. [Verifier](verify_search.py)

## Publish a tool for the next session

A module run takes an `invoke` object alongside `language` and `source`. The source exports a function that accepts `(ctx, args)`. To try the word-count example, supply the source of the [word-count module](scripts/published/word-count.tool.luau) up through its return statement and an invocation like this one.

```json
{"member":"count","args":{"directory":"../inputs","file":"notes.txt"}}
```

The implementation calls the `summarize` binding discovered through `search` and returns its `words` field. After a successful run, pass its receipt to `save`.

```json
{
  "run_id": "<run_id from run>",
  "name": "word-count",
  "publish": {
    "description": "Count whitespace-delimited words in a text document.",
    "inputs": {"directory": "string", "file": "string"},
    "returns": "number"
  }
}
```

`save` compares the contract with the observed arguments and result, then runs the Luau checker on an assignment of the exported function to the advertised type. Publication requires `luau-analyze` on the host PATH for host runs or in the pack for sandboxed runs. The spike supports a flat record of named scalar inputs and one scalar result. The supported types are `string`, `number`, and `boolean`. An atomic create writes the submitted module source and its discovery metadata together in `word-count.tool.luau` (or `.tool.clj` for Fino Lisp). A second publication at the same path returns an error.

Start another `fino mcp code --workspace DIRECTORY` against the same directory and search for `whitespace delimited document`. Search reads workspace metadata on each query. It returns `./word-count.tool.luau`, member `count`, and its typed signature. Pass a consumer to the ordinary MCP `run` tool using the returned import. For example, in Fino Lisp:

```clojure
(let [tool (require "./word-count.tool.luau")]
  (tool.count ctx {:directory (get argv 1) :file (get argv 2)}))
```

The included module also exports `main`, so the same file runs with `fino scripts/published/word-count.tool.luau DIRECTORY FILENAME`. Put the playground binary first on PATH so the nested file-summary server uses the same runner. Plain script runs keep the original shebang `save` workflow.

Run `python3 -B verify_publish.py` to publish in a temporary workspace, stop the server, discover the tool by description from a fresh process, and call it on three inputs in both languages. The verifier also checks a mismatched signature, duplicate publication, caller diagnostics, and a Fino-authored module. [Verifier](verify_publish.py)

## Run the published tool in a local Smol VM

Build the host with `cargo build --locked --features smol`. Fino Lisp and Luau can then require `@fino/smol` and call `with_machine(ctx, options, callback)`. The optional Rust provider uses `smolmachines` 1.38.1 and explicitly selects the local engine. It creates a uniquely named machine with networking off, starts it, and checks its network policy before calling the script. The callback gets `copy_in`, `write_file`, and `exec`. Guest stdout and stderr stay separate from the exit code. On callback return, error, or cooperative CLI interrupt, the provider deletes the machine and reports any cleanup error. [Rust SDK](https://smolmachines.com/docs/sdk/rust) · [Typed interface](clients/fino/smol.luau)

The [host script](scripts/smol/word-count.luau) copies a small runtime directory and an input into a fresh Alpine guest. The directory contains a Linux Fino executable, the published word-count source, and six files for the local stdio file-summary server and client. The VM runs the original module including its nested MCP call. A host-side image fetch may be needed on first use.

For Apple Silicon the verifier takes an arm64 Linux runner. With the Rust `aarch64-unknown-linux-musl` target and a matching musl GCC/G++ toolchain on PATH, build the guest from this experiment directory:

```sh
CC_aarch64_unknown_linux_musl=aarch64-unknown-linux-musl-gcc \
CXX_aarch64_unknown_linux_musl=aarch64-unknown-linux-musl-g++ \
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=aarch64-unknown-linux-musl-gcc \
CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR=target/smol-guest \
FINO_PLAYGROUND_RESOURCE_ROOT=/opt/fino \
cargo rustc --locked --target aarch64-unknown-linux-musl --bin fino -- -C link-arg=-lgcc
```

Run `python3 -B verify_smol.py --engine /path/to/matching/smolvm`. The verifier checks the guest script's SHA-256 against the published file, checks for an empty default route, and compares stdout, stderr, and exit status with a host run. It observes each machine in the engine and checks that its entry and storage directory disappear after success, a Fino Lisp callback error, and SIGINT during a running guest command. [Verifier](verify_smol.py)

## Reuse a prepared Smol image

The [image builder](build_smol_image.py) installs the Linux arm64 runner at `/usr/local/bin/fino` and its six file-summary runtime files under `/opt/fino` in an Alpine 3.22 machine. It stops that machine, packs its disk, and deletes the builder. The resulting local `.smolmachine` file boots through the same host binary built with `--features smol`. [Smol pack format](https://smolmachines.com/docs/local/pack-and-smolmachine-cli)

To bake a new image, run `python3 -B build_smol_image.py --engine /path/to/matching/smolvm` from this directory. It uses the arm64 Linux binary from the guest build above. The default output is `target/smol-images/fino-runtime.smolmachine`. Pass `--output` with a fresh path to keep another build.

Run the published tool against any text file using the [packed-image host script](scripts/smol/packed-word-count.luau):

```sh
./target/debug/fino scripts/smol/packed-word-count.luau \
  target/smol-images/fino-runtime.smolmachine \
  scripts/published/word-count.tool.luau README.md
```

`with_machine(ctx, {pack = path, network = false}, callback)` creates a fresh local machine from the pack. The callback copies the script and input into `/tmp`, then runs the guest's installed `fino`. The host script returns the guest's exit code and streams as JSON. Smol SDK 1.38.1 supplies its matching local engine for `machine create --from`. The SDK handle manages startup, file copies, execution, and deletion.

Run `python3 -B verify_smol_image.py --engine /path/to/matching/smolvm` to reuse the built image with two different inputs. The verifier compares the results to direct host runs, observes both machine and storage lifetimes, and checks that the image SHA-256 stays the same. [Verifier](verify_smol_image.py)

## Run discovered code in a packed VM over MCP

Start the code-mode server with the Smol-enabled host binary and a local pack. The workspace below contains the published tool and a four-word input.

```sh
work=$(mktemp -d)
cp scripts/published/word-count.tool.luau "$work/"
printf 'alpha café\n\ntwo\twords' > "$work/notes.txt"
./target/debug/fino mcp code --workspace "$work" \
  --smol-pack target/smol-images/fino-runtime.smolmachine
```

An MCP client calls `search` with `{"query":"whitespace delimited document"}`. Use the returned module and member to build the source for `run`. The server advertises the offline backend and the `files` argument in `tools/list`. For the example workspace, the resulting `run` arguments are:

```json
{
  "language": "luau",
  "source": "local ctx = ...; local tool = require('./word-count.tool.luau'); return tool.count(ctx, {directory = '.', file = 'notes.txt'})",
  "files": ["notes.txt"]
}
```

Every `run` on this server boots a fresh offline machine from the configured pack. `files` selects regular files from the workspace. Their relative names, including subdirectories, are preserved in the guest working directory. List the input data. Fino follows literal relative module imports recursively and copies their source into the snapshot. The pack supplies the Fino binary and file-summary runtime modules. Source, argv and optional module invocation use the guest's existing code worker.

MCP `structuredContent` carries the numeric `value` (4), `stdout` ("4\n"), `stderr` (""), `exit_code` (0), and a session-local `run_id` usable by `save`. The additional `execution` field reports the backend, machine name, and disabled network. The host deletes the VM before replying. `search` reads the host workspace catalog and `save` writes into that workspace. Omit `--smol-pack` to use the ordinary host code worker.

Run `python3 -B verify_code_smol.py --engine /path/to/matching/smolvm` for the full stdio test. It discovers the binding by description, compares native Luau and Fino Lisp consumers to host runs, observes each offline machine in the engine, checks its deletion, and exercises failed runs and saved receipts. [Verifier](verify_code_smol.py)

See [Sandbox qualification and branch handoff](SANDBOX.md) for import rules, guest publication, operational limits, reproduction commands, and the proposed upstream path.
