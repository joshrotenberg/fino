# Serve several MCP tools

From the repository root, start one Unix MCP server with two source tools.

```sh
example=crates/fino/examples/mcp-multi-tool
fino --mcp mcp serve --root . "$example/slow.luau" "$example/echo.luau"
```

The server exposes both tool names over stdio. For loopback HTTP, add `--http 127.0.0.1:0` before `--root`. The server prints the endpoint on stdout. Pass that endpoint to the example client.

```sh
fino --mcp "$example/http-client.luau" http://127.0.0.1:PORT/mcp
```

The client completes silently after finding both tools, observing a deadline on `slow`, and calling both tools successfully afterward. The server sends tool diagnostics to stderr.

Each tool definition can set `timeout` to a number of seconds, greater than 0 and at most 1800. Omit the field to use five seconds. The clock starts when the worker begins the call. Source loading retains its separate five-second deadline. A deadline returns an MCP tool error with the text `tool execution timed out`. A client can send `notifications/cancelled` to stop its own outstanding call. When the stdio client closes stdin, the server gives pending replies up to five seconds to drain before cancelling outstanding calls.

A tool keeps its own VM and handles one call at a time. Calls to other tools can run concurrently. Changes a call has already made to its tool's state can persist after a deadline or cancellation. Deadlines and cancellation use Luau safepoints and cooperative host operations. A blocking native call or a tool that repeatedly catches interruption errors may delay unwind.

Existing single-source and single-artifact commands still work. A published artifact retains the optional deadline in its tool definition.

```sh
cargo test --locked -p fino --features mcp,sqlite --test mcp_multi_tool
```

The tests exercise stdio request cancellation, a sibling reply during a running call, subsequent calls after interruption, a published-tool override beyond five seconds, stdio shutdown during a long call, and loopback HTTP recovery.
