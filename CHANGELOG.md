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
- `fino help` prints the usage text, like `fino --help`.

### Changed

- **Breaking:** `fino` freezes Luau's builtin libraries before it loads a script, and so do `fino mcp serve` and `fino mcp publish`. An assignment that replaces or adds a member of a builtin library, such as `math.floor = f` or `function string.trim() end`, now raises an error where it used to take effect. So does an assignment to the metatable that strings share, such as `getmetatable("").__index = t`. Each library stays a plain frozen table. To extend one, use a table that falls back to it, such as `setmetatable({}, {__index = string})`, which also passes `fino check` in strict mode. A module binds the builtins' names when it loads, so `_G.math = t`, `_G.type = f` or `rawset(_G, "math", t)` no longer reaches modules that are already loaded, including the one that makes the assignment. `_G.math`, `loadstring` chunks and modules loaded afterwards see the new value. A module loads at its first `require`, in built apps and published MCP tools as in a source run, and `fino mcp serve` puts the builtins' names back after each call. In exchange Luau calls builtins directly and runs top-level loops as native code. `_G` is otherwise unchanged: it holds the builtins, so `rawget(_G, "bit32")` and `pairs(_G)` find them, and it has no metatable. Script globals, `print`, `require` and host globals stay live. A Rust host keeps writable builtins unless it calls `fino::freeze_builtins`, and can undo replaced names with `fino::restore_builtins`. [Builtins are read-only](README.md#builtins-are-read-only)
- Lua conversion reports a statement that adds to or replaces a member of a builtin library when the module loads, at its original location. It wraps a plain one-line fill-in such as `table.unpack = table.unpack or unpack` as `if not table.unpack then … end`, so that it assigns only a member that is missing. A fill-in in another form is converted unchanged and fails if it runs against Luau's own library. Positions that `fino check` and `fino build` report stay those of the Lua source. [Convert Lua modules experimentally](README.md#convert-lua-modules-experimentally)
- `InterruptHandle::install_vm_hook` leaves the VM's interrupt callback unset until an interrupt or an expired deadline is due, so busy Luau no longer pays for it at every loop. `InterruptHandle::remove_vm_hook` disconnects a handle while requests may still arrive.
- `json.decode` and `json.encode` read and write Luau values directly, with no intermediate tree. Decoding is 3 to 4 times as fast and encoding 3 to 5 times as fast on documents of 0.6 to 2 MB. Results, error messages and their positions are unchanged.
- A build without the `mcp` feature decodes a JSON object's keys in document order, as builds with it already did. It used to insert them sorted.
- On x86-64 GNU/Linux the `fino` binary links the C++ and unwinding runtimes statically, so it needs only `libc` and `libm` at run time and starts about 0.5 ms sooner. Set `FINO_DEFAULT_LINK=1` or `FINO_DEFAULT_LINK=true` when building to keep the shared libraries.
- `fino` loads its standard modules from bytecode compiled with the binary and runs them in the interpreter. A script that imports seven of them starts in about 3 ms where it took 11 ms. `fino::use_prebuilt_standard_modules` does the same for an embedding VM that compiles with `fino::standard_module_compiler`. An executable made by `fino build` does not start sooner yet: it loads the standard modules it bundles as before. A build for another target now needs a C++ compiler for the host too.
- The `dist` Cargo profile builds the runner for distribution: `cargo build --locked --profile dist -p fino`. The binary is a third smaller than a `--release` build.
- Tasks that wait for a socket, a pipe, a child's exit, an HTTP response, a WebSocket message or a file change sleep until it happens. They used to look every 5 ms. A script that only waits uses no CPU, and the cost of a task switch no longer grows with the number of waiting tasks: 4,000 tasks that each yield twice finish in about 10 ms, where they took 1.5 s. [Task scheduler](docs/task-scheduler.md)
- On Unix, `InterruptHandle::request()` from another thread or a signal handler ends a scope's sleep at once. Each VM thread that waits in a scope holds three descriptors for its event loop, and a watched interrupt handle holds two more plus one for each clock.
- **Breaking:** `http.listen` keeps connections open between requests as HTTP/1.1 prescribes and answers pipelined requests in order. It used to close each connection after one response. A client that reads a response to the end of the connection now waits until the connection has been idle for 60 seconds: send `Connection: close` with the request, or read the body by its framing. That framing is `Content-Length` when the response was sent whole and chunks otherwise, where it used to be chunks always. A request with both `Content-Length` and `Transfer-Encoding` is refused with 400, where `Transfer-Encoding` used to win: send one of them. A peer that takes no response bytes for 60 seconds is closed: a Rust host with slower clients sets `HttpLimits::with_server_write_timeout`. An HTTP/1.0 peer is closed unless it asks to keep the connection. [HTTP](docs/http.md#the-listener)
- `headers` on an accepted exchange lists the request's fields in the order they arrived. Fields that repeat a name used to be grouped at the place of the first.
- A listener keeps up to 16,384 connections, where it kept 8. Further peers wait in the system's backlog, for which the listener asks 1,024 places.
- A connection between requests is closed after 60 seconds. The listener sees what the peer's system takes, which is a step of its receive window at a time, so a client that reads less than about 200 kB in each write timeout can be closed like one that reads nothing. A request still has ten seconds for its head and ten for its body.
- A response whose writer closes before its task next waits is sent with `Content-Length`. `Date` is now the first field of a response.
- `write` on a response waits while its own peer has 256 KiB unread, and for no other peer. A listener holds at most 256 MiB of unsent responses across its connections: the fuller it is, the less it holds for each peer that has stopped reading, and when a write still finds no room it closes the peers that have gone longest without taking anything. A connection's next pipelined request is taken up once its previous response has been sent.
- Responses to requests that reached a listener together are sent together, when the response to the last of them finishes or the script's tasks wait. A response that finishes with no other request waiting is still sent at once. After five milliseconds of accepting requests that were already waiting, `accept` lets the script's other tasks, its timers and other connections go first, so clients that send their next requests ahead do not hold them up.
- `http.listen` spends less CPU on each request. On a four-core Linux machine under `wrk -t2 -c8`, a short plaintext response takes about 8 microseconds of CPU, where it took 67, and the listener answers about 70,000 requests a second, where it answered 1,450. It keeps the strings of a request head of up to 1,024 bytes that arrives again, and every exchange still has its own `headers` table and rows.
- A declared body over 1 MiB is refused with 413 before any of it is read.
- A request whose handler drops it unanswered gets its 503, and a response whose writer is dropped ends, within a few seconds even when the script does nothing else. The listener runs Luau's collector in millisecond slices for an exchange that Luau has left untouched for a second or two, and ever more rarely for one that stays open.

### Fixed

- Closing a TLS 1.3 stream after `shutdown_write()` no longer resets the connection and discards the end of what was written.
