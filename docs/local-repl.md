# Local Luau REPL service

`fino repl --stdio` starts one persistent Luau workspace on a Unix host. Start it as a child process with stdin and stdout connected to the client. The service uses the same evaluator, import resolver, and cooperative interrupt mechanism as Fino's interactive REPL. Relative imports start in the child process's working directory. The `workspace` table starts empty. Its values and REPL globals survive later evaluations.

Run `fino repl --help` for the service invocation. Use `fino -i FILE` or `fino -i -e SOURCE` for an interactive terminal session. If your working directory has a runnable entry named `repl`, `fino repl` runs that entry. Use `fino ./repl --help` to pass the help flag to it.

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

## JSON-RPC over stdio

`fino repl --stdio --jsonrpc` selects JSON-RPC 2.0 over the same private pipes, with one message per line and the same 1 MiB input limit. Each process owns one workspace. Send `repl/describe` to see the methods and notifications.

### Python 3 client

On Unix with `fino` on `PATH`, paste this into a shell. This standard-library client starts Fino in a temporary directory with private pipes and gives the session ten seconds. It waits for the first result before incrementing `workspace.count` in the same workspace.

```sh
python3 -IB - <<'PY'
import json
import signal
from pathlib import Path
from shutil import which
from subprocess import PIPE, Popen
from tempfile import TemporaryDirectory

def evaluate(proc, request_id, code):
    request = {"jsonrpc": "2.0", "id": request_id, "method": "repl/eval",
               "params": {"code": code}}
    proc.stdin.write((json.dumps(request) + "\n").encode("utf-8"))
    proc.stdin.flush()
    while True:
        line = proc.stdout.readline(1 << 20)
        if not line.endswith(b"\n"):
            raise EOFError("Missing, incomplete or oversized Fino frame")
        msg = json.loads(line)
        if "id" not in msg and msg.get("method") in ("repl/started", "repl/output"):
            continue
        if msg.get("id") != request_id or "error" in msg:
            raise RuntimeError(msg)
        result = msg["result"]
        if result["status"] != "ok":
            raise RuntimeError(result)
        value, = result["values"]
        return value

def timed_out(_signum, _frame):
    raise TimeoutError("Fino session timed out")

fino = which("fino")
if fino is None:
    raise SystemExit("Install Fino and put it on PATH")
runner = Path(fino).absolute()
signal.signal(signal.SIGALRM, timed_out)
with TemporaryDirectory(dir="/tmp") as cwd:
    proc = Popen([runner, "repl", "--stdio", "--jsonrpc"], cwd=cwd,
                 stdin=PIPE, stdout=PIPE)
    try:
        signal.alarm(10)
        with proc.stdout, proc.stdin:  # Close stdin after both replies.
            first = evaluate(proc, "set",
                             "workspace.count = 41; return workspace.count")
            second = evaluate(proc, "add",
                              "workspace.count += 1; print('updated'); return workspace.count")
        if proc.wait(timeout=5):
            raise RuntimeError(f"Fino exited with {proc.returncode}")
    finally:
        signal.alarm(0)
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=5)

print(first, second, sep="\n")
PY
```

The client reads `repl/started` and `repl/output` notifications, including the `updated` message from Luau’s `print`, while waiting for each result. It prints the two returned values.

<!-- sample: output -->

```text
41
42
```

Both evaluations finish on their own. To stop a running evaluation, follow the [interrupt example](#streaming-and-interruption).

### Streaming and interruption

Send an eval request, then keep reading stdout while it runs.

```jsonl
{"jsonrpc":"2.0","id":"eval","method":"repl/eval","params":{"code":"workspace.count = 42; print(workspace.count); while true do end"}}
```

The server sends `repl/started` before entering Luau and `repl/output` as output arrives. The server-assigned `evaluation` identifies one eval even if a client reuses a completed request ID. Output carries `stream` and either UTF-8 `text` or a `bytes` array.

```jsonl
{"jsonrpc":"2.0","method":"repl/started","params":{"evaluation":1,"request_id":"eval"}}
{"jsonrpc":"2.0","method":"repl/output","params":{"evaluation":1,"stream":"stdout","text":"42\n"}}
```

Send `repl/interrupt` using the evaluation ID from `repl/started`.

```jsonl
{"jsonrpc":"2.0","id":"stop","method":"repl/interrupt","params":{"evaluation":1}}
```

The interrupt returns `requested` or `not_running`. Wait for the original eval's terminal response before sending another eval. An interrupted eval returns `{"status":"interrupted","values":[]}`, and a subsequent eval of `return workspace.count` returns `{"status":"ok","values":["42"]}`. Request IDs must be distinct while their calls are pending. Use string IDs or integers from −9007199254740991 through 9007199254740991 written in JSON integer syntax. Write zero as `0`. JSON null is accepted as an explicit ID. Hold the connection open and drain stdout for live output and interrupt acknowledgements.

The REPL accepts individual requests with named parameter objects and ignores client notifications. An unknown method returns `-32601`, invalid method parameters return `-32602`, a busy workspace returns `-32001`, and a Luau evaluation error returns `-32002`. Closing stdin interrupts the active eval and ends the process. [JSON-RPC 2.0 specification](https://www.jsonrpc.org/specification)

### Built-in codec

`require("@fino/jsonrpc")` exposes `encode(message)` and `decode(text)` in the CLI and caller-owned VMs. The codec handles a single request, notification, or response, with a 16 MiB message limit. `decode` returns the message or `nil` and an error, including `-32000` when a JSON value cannot be represented in Luau. `encode` raises on invalid messages. Both use Fino's JSON value rules, including `@fino/json.null` for explicit nulls and `@fino/json.array` for empty arrays. The codec also works with relocated standalones. Stdio framing and REPL methods belong to the REPL service.
