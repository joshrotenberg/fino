<!-- Generated from crates/fino/reference and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# Module reference

One page for each module that ships inside the `fino` binary. `fino doc` prints this list, `fino doc fs` prints a page and `fino doc fs.read` prints one entry. Programs can read the same data [as JSON](#json).

How to read a signature:

- `fs.read(ctx: Context, path: string): string` takes a context and a path and returns a string.
- `T?` means the value can be `nil`. Leave out a trailing parameter of such a type when you do not need it.
- `{T}` is an array of `T`, and `{[string]: T}` is a table with string keys.
- `()` as a result means the function returns nothing.
- `read` before a field or function means scripts can use it but not assign to it.
- `Child.wait()` is called with a dot on the value you hold, such as `child.wait()`. `Connection:query(...)` is called with a colon, such as `db:query(...)`. `fino doc` accepts both forms: `fino doc sqlite.Connection:query`.

Functions that reach outside the script take `ctx` first. A script gets it from [`host`](host.md), and that page explains the `-- fino: script` line:

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

print(#fs.list(ctx, argv[1] or "."))
```

In a directory that holds only this script it prints:

```text
1
```

A function reports a failure by raising an error. `pcall` catches it. The error is not always a string: `tostring(err)` gives its message, which can be followed by a stack trace, and `string.split(tostring(err), "\n")[1]` gives the first line.

Save an example as `example.luau`, check it with `fino check example.luau` and run it with `fino example.luau`.

## Modules

Start with [host](host.md), [fs](fs.md) and [process](process.md).

- [agent](agent.md): Start, follow and stop coding-agent runs through a provider that the host program supplies. Exports `connect`.
- [array](array.md): Map, filter, group and sort arrays without changing the input. Exports `map`, `filter`, `group_by`, `sort`.
- [base64](base64.md): Encode bytes as Base64 text and decode them again. Exports `encode`, `decode`.
- [csv](csv.md): Read and write CSV as arrays of string rows. Exports `encode`, `decode`.
- [env](env.md): Read environment variables. Exports `get`, `names`.
- [fs](fs.md): Read, write, copy, move, find and watch files and directories. Exports `read`, `read_bounded`, `read_lines`, `write`, `write_new`, `remove_file`, `copy_file`, `move_file`, `symlink`, `read_link`, `hard_link`, `mkdir`, `rmdir`, `copy_dir`, `metadata`, `list`, `walk`, `temp_dir`, `temp_file`, `glob`, `watch`.
- [gzip](gzip.md): Compress and decompress bytes in the gzip format. Exports `compress`, `decompress`.
- [hash](hash.md): Compute SHA-256 digests. Exports `sha256`.
- [host](host.md): Give a script typed access to its context and command-line arguments. Exports `arguments`.
- [http](http.md): Make HTTP requests, serve HTTP on the local machine and use WebSockets. Exports `request`, `listen`, `websocket`, `listen_websocket`.
- [io](io.md): Read standard input and write standard output and standard error. Exports `read`, `read_line`, `write`, `write_line`, `write_error`, `write_error_line`.
- [json](json.md): Encode Luau values as JSON text and decode JSON text to Luau values. Exports `encode`, `decode`, `array`, `is_array`, `null`.
- [jsonrpc](jsonrpc.md): Encode, decode and validate JSON-RPC 2.0 messages. Exports `encode`, `decode`.
- [mcp](mcp.md): Call tools on Model Context Protocol servers. Exports `with_stdio`, `with_http`, `failure`.
- [path](path.md): Join, normalize and split file paths as text, without touching the disk. Exports `join`, `normalize`, `basename`, `dirname`.
- [process](process.md): Run other programs, pass them input and read their output. Exports `run`, `shell`, `spawn`, `spawn_shell`, `pipeline`, `spawn_pty`, `id`, `parent_id`, `alive`, `exit`.
- [regex](regex.md): Search text with regular expressions. Exports `find`.
- [sqlite](sqlite.md): Open, query and change SQLite databases. Exports `null`, `integer`, `with_open`, `with_snapshot`, `with_read_only`, `with_owned_file`, `failure`.
- [sse](sse.md): Read a stream of server-sent events over HTTP. Exports `open`.
- [task](task.md): Run concurrent tasks, wait, and set deadlines. Exports `scope`, `with_timeout`, `current_scope`.
- [tcp](tcp.md): Open TCP connections, with or without TLS, and listen on the local machine. Exports `connect`, `listen`.
- [test](test.md): Compare values and expect errors in test files that `fino test` runs. Exports `equal`, `throws`.
- [time](time.md): Convert between RFC 3339 timestamps and Unix time. Exports `parse_rfc3339`, `format_rfc3339`.
- [toml](toml.md): Read and write TOML documents. Exports `decode`, `encode`, `array`, `datetime`.
- [yaml](yaml.md): Read YAML documents. Exports `decode`, `null`.
- [@lune/fs](lune-fs.md): Read files and list directories with the function names that the Lune runtime uses, for scripts written for Lune. Exports `readFile`, `readDir`.
- [@lune/process](lune-process.md): Run programs with the function names that the Lune runtime uses, for scripts written for Lune. Exports `exec`.

## Internal and type-only modules

These support the modules above. Scripts rarely need them.

- [array-sort](array-sort.md): Holds the `sort` function that `@fino/array` exports as `array.sort`.
- [context-check](context-check.md): Holds the check that the standard modules use to report a call without the script context.
- [env-types](env-types.md): Holds the context type for `@fino/env`.
- [fs-types](fs-types.md): Holds the types that `@fino/fs` uses.
- [fs-walk](fs-walk.md): Holds the directory walker behind `fs.walk`.
- [fs-watch](fs-watch.md): Holds the directory watcher that `@fino/fs` exports as `fs.watch`.
- [io-types](io-types.md): Holds the context types for `@fino/io`.
- [lua-wrapper-host](lua-wrapper-host.md): Runs Lua 5.4 libraries that were converted with `fino convert` and expect luv, dkjson and POSIX standard input.
- [lua-wrapper-host/dkjson](lua-wrapper-host-dkjson.md): Returns the dkjson replacement from `@fino/lua-wrapper-host`.
- [lua-wrapper-host/luv](lua-wrapper-host-luv.md): Returns the luv replacement from `@fino/lua-wrapper-host`.
- [lua-wrapper-host/posix-stdin](lua-wrapper-host-posix-stdin.md): Returns the standard input replacement from `@fino/lua-wrapper-host`.
- [path-types](path-types.md): Holds the context types for `@fino/path`.
- [sse-parser](sse-parser.md): Decodes the text of an event stream for `@fino/sse`.
- [task-types](task-types.md): Holds the types that `@fino/task` uses.

## JSON

`fino doc --json` prints signatures and summaries for programs, as one JSON object on each line. The pages have the full text and the examples.

- `fino doc --json` prints the `name` and `summary` of every function and value.
- `fino doc --json process` prints those of one module.
- `fino doc --json process.run` prints one entry. It also takes a type, `process.RunOptions`, and a member, `process.RunOptions.timeout`.

The line for `process.run`, spread out here:

```json
{
  "name": "process.run",
  "kind": "function",
  "signature": "process.run(ctx: Context, argv: {string}, options: RunOptions?): RunResult",
  "summary": "Runs a program, waits for it to exit and returns the result.",
  "params": [
    {
      "name": "ctx",
      "type": "Context",
      "optional": false
    },
    {
      "name": "argv",
      "type": "{string}",
      "optional": false
    },
    {
      "name": "options",
      "type": "RunOptions?",
      "optional": true
    }
  ],
  "returns": "RunResult",
  "types": [
    "process.RunOptions",
    "process.RunResult"
  ]
}
```

- `kind` is `function`, `value` or `type`. A value has a `signature` and a `type`. A type without named members has a `type`.
- `summary` is the first sentence of the description, or the whole text for a member. It is `null` when nothing is written yet.
- Types are Luau types, written as on the pages. `optional` is true when the type is written with `?` or `nil`.
- `returns` is `()` for a function that returns nothing.
- `types` lists the names to look up next, so use it instead of the names in a signature. It leaves out the context types, because a script passes the `ctx` from `host.arguments(...)`.
- A type with named members has `members`, and `includes` names the types whose members it also has. A member has a `name` and `summary`, then either `signature`, `params` and `returns` or `type` and `optional`. `read_only` is true when a script can read it but not assign to it.
- A member that comes from an included type is printed under the name of that type: `fino doc --json sqlite.Connection.query` prints `sqlite.Statements.query`.

A name that does not exist prints the closest names on standard error and exits with status 1. The internal modules are not included.
