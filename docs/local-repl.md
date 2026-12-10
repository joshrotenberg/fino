# Local Luau REPL service

`fino repl --stdio` starts one persistent Luau workspace on a Unix host. Start it as a child process with stdin and stdout connected to the client. The service uses the same evaluator, import resolver, and cooperative interrupt mechanism as Fino's interactive REPL. Relative imports start in the child process's working directory. The `workspace` table starts empty. Its values and REPL globals survive later evaluations.

The client writes one UTF-8 JSON object per line, with a newline delimiter and a maximum frame size of 1 MiB. Request IDs are positive, strictly increasing integers in the JSON safe range. The service consumes a fresh ID even when its request fails schema validation or gets a `busy` response. It accepts one evaluation at a time and responds with `busy` while another evaluation is running. Control requests remain available during evaluation. Wait for `done` before submitting the next evaluation.

```jsonl
{"id":1,"op":"describe"}
{"id":2,"op":"eval","code":"workspace.count = 41; return workspace.count"}
{"id":3,"op":"eval","code":"workspace.count += 1; print(workspace.count); while true do end"}
{"id":4,"op":"interrupt","target":3}
{"id":5,"op":"eval","code":"workspace.count"}
```

In this exchange, send the interrupt after receiving the output from evaluation 3. Wait for evaluation 3's terminal response before submitting 5. Eval 5 returns `42`. The interrupted evaluation keeps changes it made to live objects before it stopped.

| Response `type` | Payload |
| --- | --- |
| `description` | `protocol`, `language`, and the supported `ops`. |
| `out` | `stream` plus UTF-8 `text` or a `bytes` array when the output chunk contains invalid UTF-8. |
| `value` | One rendered REPL result. An evaluation can send several values. |
| `done` | Terminal `status` and an optional `error`. Every response carries the originating request `id`. An unframed or invalid request without a usable ID returns `id: null`. |

`interrupt` returns `requested` if it found the target evaluation and `not_running` otherwise. The target's `done` frame settles the evaluation, which may have finished before the cooperative hook delivered the interrupt. Closing protocol stdin requests interruption of any active evaluation and ends the session. Oversized and unterminated frames send an `invalid` response and end the session. Malformed JSON and schema errors on complete frames leave the session open. Drain stdout as the evaluation runs so the pipe can carry live output and control responses.

Protocol output owns the child's stdout. `print` and `ctx.io` emit framed output. Raw inherited subprocess output goes to the child's stderr. Keep these process streams separate. Protocol stdin is reserved for the client, so the workspace has no terminal read binding. The process uses the CLI's capabilities and working directory, including its normal filesystem and subprocess access. Launch it for a trusted local client over its private pipes. Use protocol interrupts for individual evaluations and ordinary process signals for process control.

## nREPL compatibility

The shared concepts are request IDs, a persistent session, streamed output and an interrupt that targets an evaluation ID. nREPL's standard wire format is bencode. Its client lifecycle commonly uses `clone` and `close`, carries a session ID, and uses `interrupt-id` to target an evaluation. This experiment uses newline-delimited JSON, one implicit session per process, and EOF for session closure. A stock nREPL client's bencoded `describe` request fails the JSON frame check, as the fixture verifies. [nREPL client model](https://github.com/nrepl/nrepl/blob/master/doc/modules/ROOT/pages/building_clients.adoc) · [nREPL operations](https://github.com/nrepl/nrepl/blob/master/doc/modules/ROOT/pages/ops.adoc)

A generic nREPL client adapter could translate framing, session lifecycle, response envelopes, and interrupt IDs while keeping Luau source and display values. Editor features built around Clojure namespaces, completions, and middleware need a separate compatibility check. The Fino JSON protocol gives an editor or local tool a small interface without requiring that adapter.

## Verification

```sh
cargo test --locked --test local_repl
```

The client fixture requires a project module, evaluates twice in the same workspace, reads output before a running evaluation settles, tries an older interrupt target, interrupts the active ID, and reads the changed workspace afterward. Other cases verify binary output, EOF interruption, recovery from malformed JSON and schema errors, and closure on broken framing. A separate Python client reproduced the live `41` to `42` exchange on macOS arm64. [Client fixture](../crates/fino/tests/local_repl.rs)
