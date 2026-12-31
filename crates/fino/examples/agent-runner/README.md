# Agent runner prototype

Run one Claude Code or Codex CLI turn and print one JSON result. From the repository root, copy [review.json](review.json) or [implementation.json](implementation.json) to a regular file and edit the prompt and working directory for your task. The implementation template expects a local task brief named TASK.md.

```sh
runner=crates/fino/examples/agent-runner
fino "$runner/run.luau" request.json
fino build "$runner/run.luau" -o agent-runner
./agent-runner request.json
```

The request takes these fields.

| Field | Meaning |
| --- | --- |
| `provider` | Required. Use `claude` or `codex`. |
| `prompt` | Required. Nonempty text passed to the CLI over stdin. |
| `cwd` | Optional child working directory, relative to the caller if supplied as a relative path. Defaults to the caller's working directory. |
| `timeout` | Optional turn deadline in seconds. Accepts fractions from 0.001 to 1800 seconds, inclusive. Defaults to 60 seconds. |
| `executable` | Optional executable override, intended for fixture runs or a caller-owned wrapper. Defaults to the provider command on PATH. Use an absolute path for a fixture. |

The script uses the installed CLI's permissions and configuration. A prompt asking for edits needs a working directory where the provider permits edits. The request file limit is 1 MiB. See the [Claude CLI](https://code.claude.com/docs/en/headless) and [Codex CLI](https://developers.openai.com/codex/noninteractive) references for provider behavior.

## Result

A successful fixture run returns these fields. JSON key order is unspecified.

```json
{"provider":"codex","status":"ok","text":"fixture answer","exit_code":0,"error":null}
```

- `status` is `ok`, `timeout`, or `error`. Success requires complete prompt transfer, a provider completion event and exit code zero. A Codex reconnect event can precede a successful completion.
- `text` holds the latest complete top-level assistant text seen so far, or an empty string. Claude's successful result supplies its final text. Codex supplies text in completed agent-message items. Intermediate text survives errors and deadlines. Incomplete JSON records at the deadline are discarded. A valid last record may end at EOF without a newline.
- `exit_code` is the child's observed numeric exit code. It is null when the runner has no numeric exit code, including signal termination.
- `error` is null on success and otherwise holds a code from the table below. `provider` is null for invalid requests.

| Error code | Meaning |
| --- | --- |
| `invalid_request` | An argument or request file is missing, unreadable, larger than 1 MiB, or invalid. |
| `obsolete_timeout_ms` | The request contains `timeout_ms`. Use `timeout` in seconds, even when supplying a fraction. |
| `spawn_failed` | The provider process could not start. |
| `process_io` | A process operation or scope cleanup failed. The provider's stderr is drained and discarded. |
| `deadline_exceeded` | The deadline expired while running or draining the provider. |
| `output_limit` | A stdout record exceeded 1 MiB or total stdout exceeded 8 MiB. The runner cancels the process scope. |
| `invalid_stream` | Stdout contained invalid JSON or an invalid event the runner uses. |
| `provider_failed` | A provider event reported failure. |
| `child_exit` | The provider exited unsuccessfully. |
| `prompt_incomplete` | The provider closed stdin before the runner transferred the prompt. |
| `missing_completion` | The provider exited without its completion event. |

The launcher writes one complete JSON line to stdout and then exits with the status below. The JSON field `exit_code` describes the provider process.

| Launcher status | Meaning |
| --- | --- |
| 0 | The turn succeeded. |
| 2 | The request was invalid or used the obsolete timeout field. |
| 124 | The deadline expired. |
| 1 | Another provider or protocol error occurred. |

Anticipated errors are reported through the JSON result with no traceback. The deadline covers the provider process and its pipes. On Linux and macOS, Fino cleans up the provider's process group on timeout and when Fino receives SIGTERM, including when the direct provider has exited and a descendant still holds a pipe open. SIGTERM ends the launcher with status 143. A descendant that leaves the provider's process group is outside this cleanup. [#323](https://github.com/joshrotenberg/fino/pull/323)

## Verify with fixtures

From the repository root on a supported Unix build host:

```sh
cargo build --locked -p fino --features mcp,sqlite
runner=crates/fino/examples/agent-runner
target/debug/fino check "$runner/run.luau"
target/debug/fino check "$runner/verify.luau"
target/debug/fino "$runner/verify.luau" "$PWD/target/debug/fino" "$PWD/$runner"
```

The last command prints `agent runner fixtures passed for source and standalone`. It checks the launcher exit statuses and JSON fields for both protocols, including malformed requests and streams, oversized stdout, partial text retained on fractional deadlines, and direct-child cleanup. For each provider and entry point, a FIFO witnesses descendant cleanup after a timeout, after the direct provider has exited, and after a SIGTERM sent to the launcher started by the verifier. Both entry points use deterministic shell fixtures and synthetic input.
