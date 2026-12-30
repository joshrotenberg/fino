# MCP tools

Fino can serve tools over the [Model Context Protocol](https://modelcontextprotocol.io) and call tools of other servers.

Every function, option and limit: [`mcp`](../reference/mcp.md) in the module reference.

## Write a tool

A tool is a module that returns a description in `tool` and a function in `run`. The input and output are JSON Schemas. This one counts the words in a text.

<!-- sample: file=word-count.luau -->

```luau
--!strict
type Args = {text: string}

return {
    tool = {
        name = "word_count",
        description = "Count whitespace-separated words in a string.",
        input = {
            type = "object",
            properties = {text = {type = "string"}},
            required = {"text"},
            additionalProperties = false,
        },
        output = {
            type = "object",
            properties = {words = {type = "integer", minimum = 0}},
            required = {"words"},
            additionalProperties = false,
        },
    },
    run = function(args: Args)
        local words = 0
        for _ in string.gmatch(args.text, "%S+") do
            words += 1
        end
        return {words = words}
    end,
}
```

An MCP client starts the server with the command `fino --mcp mcp serve --root . word-count.luau` and talks to it over standard input and output. A Fino script can be that client.

<!-- sample: file=count-words.luau mcp -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local json = require("@fino/json")
local mcp = require("@fino/mcp")
local context, argv = host.arguments(...)
local ctx = context :: host.Context & mcp.Context

local server = {
    command = "fino",
    args = {"--mcp", "mcp", "serve", "--root", ".", "word-count.luau"},
}
local result = mcp.with_stdio(ctx, server, function(client)
    return client.call_tool("word_count", {text = argv[1] or ""})
end)
print(json.encode(result.structuredContent))
```

```sh
fino --mcp count-words.luau "three small words"
```

<!-- sample: output -->

```text
{"words":3}
```

## Serve several tools

Name several files after `--root DIRECTORY` to serve all of them. A call may take five seconds. Set `timeout` in the description of a tool for another limit, in seconds, up to 1800. This tool may take a minute.

<!-- sample: file=shout.luau -->

```luau
--!strict
type Args = {text: string}

return {
    tool = {
        name = "shout",
        description = "Return the text in capital letters.",
        timeout = 60,
        input = {
            type = "object",
            properties = {text = {type = "string"}},
            required = {"text"},
            additionalProperties = false,
        },
        output = {
            type = "object",
            properties = {text = {type = "string"}},
            required = {"text"},
            additionalProperties = false,
        },
    },
    run = function(args: Args)
        return {text = string.upper(args.text)}
    end,
}
```

A client has a limit of its own, ten seconds for each call. The last argument of `mcp.with_stdio` raises it.

<!-- sample: file=two-tools.luau mcp -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local json = require("@fino/json")
local mcp = require("@fino/mcp")
local context = host.arguments(...)
local ctx = context :: host.Context & mcp.Context

local server = {
    command = "fino",
    args = {"--mcp", "mcp", "serve", "--root", ".", "word-count.luau", "shout.luau"},
}
local settings: mcp.Settings = {timeout = 60}
local results = mcp.with_stdio(ctx, server, function(client)
    return {
        client.call_tool("word_count", {text = "green tea"}),
        client.call_tool("shout", {text = "green tea"}),
    }
end, settings)
for _, result in results do
    print(json.encode(result.structuredContent))
end
```

```sh
fino --mcp two-tools.luau
```

<!-- sample: output -->

```text
{"words":2}
{"text":"GREEN TEA"}
```

Each tool handles one call at a time. Calls to different tools can run at the same time. [Example with several tools](../../crates/fino/examples/mcp-multi-tool)

## Discover and call MCP tools over stdio

Build with the optional `mcp` Cargo feature, then pass `--mcp` before the script or `check` subcommand to enable the `@fino/mcp` import. The file-summary example starts a Unix stdio server, discovers `file_summary` and its schemas, and calls it with a filename.

<!-- sample: checkout -->

```sh
cargo build --locked --features mcp
example="$PWD/crates/fino/examples/mcp-file-summary"
fixture=$(mktemp -d)
printf 'one two\n\nlast word' > "$fixture/notes.txt"

fino --mcp check "$example/client.luau"
fino --mcp "$example/client.luau" fino "$fixture" "$example/tool.luau" notes.txt
```

The client prints the discovered definition and a result whose `structuredContent` has 18 bytes, 3 lines and 4 words. The stdio launcher can also be used directly as `fino --mcp mcp serve --root DIRECTORY TOOL [TOOL ...]`. It loads local modules that each export `tool` (name, description, input schema, output schema and an optional `timeout`) and `run(args, ctx)`. The example's filesystem provider reads one regular file by basename from the configured root, with a 1 MiB limit and symlink traversal disabled. The launcher stops the Luau code of a call after the `timeout` of the tool, or after five seconds without it, and sends script output and handler diagnostics to stderr. [Luau client](../../crates/fino/examples/mcp-file-summary/client.luau) · [Tool](../../crates/fino/examples/mcp-file-summary/tool.luau)

Use `mcp.with_stdio(ctx, {command = executable, args = argv}, callback)`. The callback gets `list_tools()` and `call_tool(name, arguments)`. The server validates inputs and structured results against the tool's schemas. A tool failure is returned in the result's `isError` field. Provider and protocol failures raise a script error. After catching one with `pcall`, `mcp.failure(ctx, err)` returns a kind, message, and the JSON-RPC error code when available. A Rust host can downcast to `fino::mcp::McpError`.

Initialization, discovery, and each call have a 10-second default budget. Pass an optional settings table after the session callback to set `timeout` to a finite number of seconds greater than 0 or register `on_progress`. An earlier host operation deadline wins. The progress callback receives updates for the active tool call, including its progress token, current value, and optional total and message. Bursts can coalesce into the latest update. The callback runs on the VM thread and cannot call back into the same connection. The launcher closes the child and expires the client when the session callback returns or raises.

Rust hosts enable the Cargo feature and call `fino::mcp::install(&lua, &ctx, interrupt.clone())` before loading the script. They can check its imports with `fino::mcp::check_file`. The provider is synchronous and runs on the VM's thread. On a Tokio host, drive the VM from a dedicated thread outside the async runtime. [MCP module](../../crates/fino/stdlib/mcp.luau) · [CLI and Rust host parity tests](../../crates/fino/tests/mcp.rs)

## Serve the same tool over Streamable HTTP

Add `--http 127.0.0.1:0` to bind an ephemeral loopback port. The server prints its `/mcp` URL on stdout. Pass that URL to `mcp.with_http(ctx, url, callback, settings?)`, which uses the same client, timeout, progress, and error interfaces. HTTP accepts a request budget of up to 30 seconds and gives session teardown its own short budget. The Unix launcher accepts loopback IP addresses and preserves Host and Origin validation.

<!-- sample: background capture="endpoint:http://[0-9.:]+/mcp" -->

```sh
fino --mcp mcp serve --http 127.0.0.1:0 --root "$fixture" "$example/tool.luau"
```

In another terminal, set `endpoint` to the URL printed by the server.

```sh
fino --mcp "$example/http-client.luau" "$endpoint" notes.txt
```

The HTTP client connects directly to the supplied URL with redirects disabled. The same file-summary call returns the same discovery and result fields over both transports. [HTTP client example](../../crates/fino/examples/mcp-file-summary/http-client.luau) · [Transport parity tests](../../crates/fino/tests/mcp_http.rs)

## Generate a typed Luau wrapper

Use the `example` and `fixture` paths from the previous example. The generator accepts a tool name followed by the stdio server command and its arguments. It reads the live input and output schemas from `tools/list` and writes a strict Luau module.

Pass `TOOL_NAME --http ENDPOINT` to generate from Streamable HTTP. The batch file-summary tool exercises an input array, an output array of typed records, and an optional result field. Author tools with `json.array(rows)` when an empty array needs to stay `[]` over the wire. When discovery omits an output schema, the generated wrapper returns an object with unknown field values and still checks for object-shaped structured content. [Batch file-summary tool](../../crates/fino/examples/mcp-file-summary/batch-tool.luau)

```sh
generated=$(mktemp)
fino --mcp "$example/generate-wrapper.luau" file_summary \
    fino --mcp mcp serve --root "$fixture" "$example/tool.luau" > "$generated" &&
    mv "$generated" "$example/file-summary-tool.luau"

fino --mcp check "$example/typed-client.luau"
fino --mcp "$example/typed-client.luau" fino "$fixture" "$example/tool.luau" notes.txt
```

The caller gets `Args` with a required string `file` and `Output` with numeric `bytes`, `lines`, and `words`. Change the filename argument in the caller to `42` and `fino check` flags the number in the original source. The wrapper raises tool errors and checks the types of fields in the response before returning it. [Generator](../../crates/fino/examples/mcp-file-summary/generate-wrapper.luau) · [Generated wrapper](../../crates/fino/examples/mcp-file-summary/file-summary-tool.luau) · [Luau caller](../../crates/fino/examples/mcp-file-summary/typed-client.luau)

The generator supports closed object inputs with required or optional scalar fields, optional nullable scalars, and arrays of scalars or string enums. Omitted fields stay absent, and empty arrays are sent as `[]`. Published output schemas support closed records with scalar, array, and nested object fields. Integer fields use Luau `number`. The wrapper checks that integer results are whole numbers, and the server validates schema refinements such as `minLength` and `minimum`.

## Publish a local tool artifact

`mcp publish` checks the tool and packages its literal runtime imports into a source-only artifact. `mcp inspect` reads the tool name, schemas, module inventory, declared capabilities, and source checksum directly from the manifest. Publication requires a new output path and a repeatable tool definition.

```sh
fino --mcp mcp publish --fs-read "$example/batch-tool.luau" -o batch.finomcp
fino --mcp mcp inspect batch.finomcp
fino --mcp mcp serve --root "$fixture" --artifact batch.finomcp
```

Run `fino --mcp mcp serve --help`, `fino --mcp mcp publish --help`, or `fino --mcp mcp inspect --help` for command-specific usage. Each also accepts `-h`. To inspect an artifact named `--help` or `-h`, pass its path as `./--help` or `./-h`.

Copy the artifact to another workspace and use it with an MCP-enabled Fino runner over stdio or loopback HTTP. The filesystem root is granted at serve time, so each workspace can supply its own input directory. A package declaring `read_file` through `--fs-read` requires `--root`. The grant allows reads of regular files by basename, with the same limits as source tools. The SHA-256 identifies the packaged source bytes. [Relocation and grant tests](../../crates/fino/tests/mcp_publish.rs)

For offline execution, configure `fino --mcp mcp serve-offline` as the stdio server for the published artifact. The launcher verifies a digest-pinned Smol pack and stages the files listed with `--input`. Clients discover and call the tool over the same MCP interface. [Offline artifact workflow](../execution-providers.md#serve-a-published-artifact-offline)
