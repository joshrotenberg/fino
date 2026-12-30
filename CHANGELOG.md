# Changelog

Notable changes to Fino. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Fino has not had a public release, so everything is under Unreleased.

## Unreleased

The first release, 0.1.0, is planned as a preview of the Luau runtime and project automation. [Release scope](https://github.com/joshrotenberg/fino/issues/137)

### Added

- A CLI that runs, checks and tests Luau, with an embedded Luau analyzer, a REPL and a debugger over stdio.
- A typed standard library under `@fino/*` for files, paths, processes, tasks, HTTP, TCP, JSON, CSV, TOML, YAML, regular expressions, time, hashing, gzip and base64.
- Project tasks and watch mode.
- Standalone executables in source and bytecode form.
- A Rust embedding API.
- Optional features: MCP over stdio and Streamable HTTP (`mcp`), SQLite (`sqlite`) and experimental Lua source conversion (`lua-conversion`).
- A [cookbook](crates/fino/examples/cookbook) of ten everyday scripts.
- `HttpLimits` and `install_http_with_limits` in the Rust embedding API. A host sets how many connections an `http.listen` server keeps, its read, idle and write timeouts, and how many response bytes it holds for peers that have not taken them. [HTTP](docs/http.md#the-listener)
- An optional `events` table on a custom task clock, through which a provider wakes the task that waits for it. [Task scheduler](docs/task-scheduler.md)

### Changed

- Tasks that wait for a socket, a pipe, a child's exit, an HTTP response, a WebSocket message or a file change sleep until it happens. They used to look every 5 ms. A script that only waits uses no CPU, and the cost of a task switch no longer grows with the number of waiting tasks. [Task scheduler](docs/task-scheduler.md)
- On Unix, `InterruptHandle::request()` from another thread or a signal handler ends a scope's sleep at once. Each VM thread that waits in a scope holds three descriptors for its event loop, and a watched interrupt handle holds two more plus one for each clock.
- `http.listen` keeps connections open between requests as HTTP/1.1 prescribes and answers pipelined requests in order. It used to close each connection after one response. An HTTP/1.0 peer is closed unless it asks to keep the connection. [HTTP](docs/http.md#the-listener)
- A listener keeps up to 16,384 connections, where it kept 8. Further peers wait in the system's backlog, for which the listener asks 1,024 places.
- A connection between requests is closed after 60 seconds. A peer that takes no response bytes for 60 seconds is closed. The listener sees what the peer's system takes, which is a step of its receive window at a time, so a client that reads less than about 200 kB in each write timeout can be closed like one that reads nothing. A request still has ten seconds for its head and ten for its body.
- A response whose writer closes before its task next waits is sent with `Content-Length`. Every response used to be chunked. `Date` is now the first field of a response.
- `write` on a response waits while its own peer has 256 KiB unread, and for no other peer. A listener holds at most 256 MiB of unsent responses across its connections: the fuller it is, the less it holds for each peer that has stopped reading, and when a write still finds no room it closes the peers that have gone longest without taking anything. A connection's next pipelined request is taken up once its previous response has been sent.
- A request with both `Content-Length` and `Transfer-Encoding` is refused with 400, where `Transfer-Encoding` used to win. A declared body over 1 MiB is refused with 413 before any of it is read.
- A request whose handler drops it unanswered gets its 503, and a response whose writer is dropped ends, within a few seconds even when the script does nothing else. The listener runs Luau's collector in millisecond slices for an exchange that Luau has left untouched for a second or two, and ever more rarely for one that stays open.

### Fixed

- Closing a TLS 1.3 stream after `shutdown_write()` no longer resets the connection and discards the end of what was written.
