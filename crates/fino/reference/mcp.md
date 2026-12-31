Call tools on Model Context Protocol servers.

The module is a client. A connection lasts for one callback: `mcp.with_stdio` starts a program and talks to it through its standard input and output, and `mcp.with_http` connects to a server that is already running. Both pass a `Client` to the callback, close the connection when the callback ends, and return the first value that the callback returned.

The module needs the `--mcp` option in front of the script: `fino --mcp script.luau` and `fino --mcp check script.luau`. Without the option, `require("@fino/mcp")` raises an error. In a build made without the `mcp` feature, the option itself is an error. `ctx.mcp` is not part of `host.Context`, so a strict script casts its context as the examples do.

While a request waits for the server, the whole script waits. Other tasks do not run.

On Unix, `fino --mcp mcp serve --root DIRECTORY TOOL...` turns Luau files into a server with one tool for each file, as the examples show. A file returns a `tool` table with the name, description and JSON Schema of the input, and a `run` function. `run` must return a table with string keys. It has five seconds for each call, or the number of seconds in the `timeout` field of the `tool` table, at most 1800. A call that takes longer gives the client a result with `isError` set to `true`. The server reads standard input, or listens on a loopback address with `--http 127.0.0.1:0` after `serve`. The examples start `/proc/self/exe`, which on Linux is the `fino` that runs the script. Write `"fino"` instead when it is on your `PATH`.

## with_stdio

Starts `options.command`, connects to it and calls `use` with a `Client`. When `use` returns or raises, Fino closes the connection and stops the program. On Unix it also stops the processes that the program started.

The program inherits the environment and the working directory of the script. Its standard error goes to the standard error of the script. There is no option to change these.

A tool that reports a failure gives a normal result with `isError` set to `true`. The function raises when the program cannot start, the connection fails, a request takes too long, or the server answers with a protocol error. Use `mcp.failure` to tell these apart. An error that `use` raises is passed on unchanged.

```text file=words.luau
--!strict
type Args = {text: string}

return {
    tool = {
        name = "word_count",
        description = "Count the words in a text.",
        input = {
            type = "object",
            properties = {text = {type = "string"}},
            required = {"text"},
        },
    },
    run = function(args: Args)
        return {words = #string.split(args.text, " ")}
    end,
}
```

```luau features=mcp platforms=linux reason="it starts `/proc/self/exe`, which is the running `fino`"
--!strict
-- fino: script
local host = require("@fino/host")
local mcp = require("@fino/mcp")
local ctx = host.arguments(...) :: host.Context & mcp.Context

local server = {
    command = "/proc/self/exe",
    args = {"--mcp", "mcp", "serve", "--root", ".", "words.luau"},
}
local words = mcp.with_stdio(ctx, server, function(client)
    for _, tool in client.list_tools() do
        print(tool.name, tool.description)
    end

    local rejected = client.call_tool("word_count", {text = 5})
    print(rejected.isError, rejected.structuredContent)

    local result = client.call_tool("word_count", {text = "one two three"})
    return assert(result.structuredContent).words
end)
print(words)
```

```text
word_count	Count the words in a text.
true	nil
3
```

## with_http

Connects to the server at `url` and calls `use` with a `Client`, as `mcp.with_stdio` does. It uses the streamable HTTP transport of the protocol.

`url` starts with `http://` or `https://` and has no user name, password or fragment. Fino does not follow redirects and does not use a proxy. There is no way to send your own headers, so a server that needs a token in a header cannot be used. `timeout` can be at most 30.

```text file=words.luau
return {
    tool = {
        name = "word_count",
        description = "Count the words in a text.",
        input = {type = "object", properties = {text = {type = "string"}}},
    },
    run = function(args)
        return {words = #string.split(args.text, " ")}
    end,
}
```

```luau features=mcp platforms=linux reason="it starts `/proc/self/exe`, which is the running `fino`"
--!strict
-- fino: script
local host = require("@fino/host")
local mcp = require("@fino/mcp")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...) :: host.Context & mcp.HttpContext

task.scope(ctx, function(scope)
    local server = process.spawn(ctx, scope, {
        "/proc/self/exe", "--mcp", "mcp", "serve",
        "--http", "127.0.0.1:0", "--root", ".", "words.luau",
    })
    -- The server prints its URL when it is ready.
    local line = ""
    while not string.find(line, "\n", 1, true) do
        line ..= assert(server.read_stdout(), "the server stopped")
    end
    local url = string.split(line, "\n")[1]

    local words = mcp.with_http(ctx, url, function(client)
        local result = client.call_tool("word_count", {text = "one two three"})
        return assert(result.structuredContent).words
    end)
    print(words)
end)
```

```text
3
```

## failure

Describes an error that `pcall` caught from `mcp.with_stdio`, `mcp.with_http` or a function of a `Client`. Pass the error itself, not `tostring(err)`. Returns `nil` for an error that did not come from this module, such as one raised by your own callback.

```luau features=mcp platforms=unix reason="it starts `sleep`"
--!strict
-- fino: script
local host = require("@fino/host")
local mcp = require("@fino/mcp")
local ctx = host.arguments(...) :: host.Context & mcp.Context

local function connect(command: string, args: mcp.Args)
    local ok, err = pcall(function()
        return mcp.with_stdio(ctx, {command = command, args = args}, function(client)
            return #client.list_tools()
        end, {timeout = 0.2})
    end)
    local failure = mcp.failure(ctx, err)
    print(ok, if failure then failure.kind else "other")
end

connect("no-such-program", {})
connect("sleep", {"5"})
print(mcp.failure(ctx, "my own error"))
```

```text
false	connect
false	timeout
nil
```

## type Client

A connection to one server. Its functions work only until the callback ends and raise after that.

- `list_tools`: asks the server for its tools and returns all of them. Fino follows the pages of a long list. Raises when a schema holds a number that `Result` does not allow.
- `call_tool(name, arguments)`: calls a tool and returns its result. `arguments` is a table with string keys, or `{}` for none, and must be a value that `json.encode` accepts. A tool that fails, or a server that rejects the arguments, usually gives a result with `isError` set to `true`. Raises when the server answers with a protocol error, as `fino mcp serve` does for an unknown tool.

## type Options

The program that `mcp.with_stdio` starts. An unknown key raises an error.

- `command`: the program. A name without a slash is looked up in `PATH`. No shell reads it.
- `args`: the arguments, one string each. The field is required, so write `args = {}` for none.

## type Settings

Optional settings for one connection. An unknown key raises an error.

- `timeout`: the time limit for each request in seconds. It is above 0 and can have a fraction. It applies to the first exchange with the server, to each call of `list_tools` and to each call of `call_tool`, and not to the connection as a whole. Default 10.
- `on_progress`: a function that Fino calls when the server reports progress on the current `call_tool`. Updates that arrive close together can be merged, so that you see only the latest. An error in the function ends the call with that error. The function cannot use the same client: that raises an error of the kind `"busy"`.

## type Progress

One progress report from a server.

- `progressToken`: the number that Fino gave the request.
- `progress`: how far the work is, in a unit that the server chooses.
- `total`: the value of `progress` at the end, or `nil` when the server does not know it.
- `message`: a text about the current step, or `nil`.

## type Tool

A tool that a server offers.

- `name`: the name to pass to `call_tool`.
- `description`: what the tool does, or `nil`.
- `inputSchema`: the JSON Schema of the arguments, as a table.
- `outputSchema`: the JSON Schema of `structuredContent`, or `nil` when the server gives none.

## type Result

What a tool returned.

- `isError`: `true` when the tool failed. The reason is in `content`. Otherwise `false` or `nil`.
- `structuredContent`: the result as a table, or `nil` when the tool gives none. Its fields have the type `unknown`, so check or cast them. A result with an integer beyond plus or minus 9007199254740991, or with any whole number beyond 64 bits, raises an error.
- `content`: the result as a list of parts for a language model. A text part has the fields `type = "text"` and `text`.

## type Failure

Why an MCP operation failed.

- `kind`: what went wrong. `"connect"`: the connection could not be set up, for example because the program does not exist. `"transport"`: the connection broke, the program ended, or an HTTP server could not be reached. `"protocol"`: the server answered with an error or with a result that the protocol does not allow. `"timeout"`: a request took longer than the `timeout` setting. `"deadline"`: a time limit around the call ran out, such as that of `task.with_timeout`. `"interrupted"`: the script was asked to stop. `"invalid"`: an argument or a setting is wrong. `"busy"`: `on_progress` used the client. `"runtime"`: the program that embeds Fino cannot run a connection here.
- `code`: the JSON-RPC error code from the server. Only the kind `"protocol"` can have one, and it can be `nil` there too.
- `message`: a description for people.
