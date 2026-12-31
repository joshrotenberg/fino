# Agent runner prototype

Run one Claude Code or Codex CLI turn and print one JSON result. From the repository root, copy [review.json](review.json) or [implementation.json](implementation.json) to a regular file and edit the prompt and working directory for your task. The turn is read-only unless the request says `write`. The implementation template expects a local task brief named TASK.md.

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
| `access` | Optional. `read` is the default. `write` lets the turn change files in `cwd` and `directories`. |
| `network` | Optional. `true` allows network access from commands, web fetches and web search. Defaults to `false`. |
| `directories` | Optional list of extra directories the turn works in, relative to the caller. With Codex and `write`, a path cannot contain `*`, `?`, `[` or `]`. |
| `keep_env` | Optional list of environment variables to keep although they look like credentials. The agent's commands see them too. |
| `settings` | Optional. `none` is the default, `user` loads your own settings of the CLI, and `project` loads yours and those in the working directory. |
| `executable` | Optional executable override, intended for fixture runs or a caller-owned wrapper. Defaults to the provider command on PATH. Use an absolute path for a fixture. |

An unknown field or a value of the wrong type is an error. The request file limit is 1 MiB. See the [Claude CLI](https://code.claude.com/docs/en/headless) and [Codex CLI](https://developers.openai.com/codex/noninteractive) references for provider behavior.

## What the agent can do

One request means the same on both CLIs. The runner sets their sandbox, permission and settings flags, and by default ignores your own configuration. [access.luau](access.luau)

| | `read` | `write` |
| --- | --- | --- |
| Run commands | Yes, in the CLI's sandbox | Yes, in the CLI's sandbox |
| Change files in `cwd` and `directories` | No | Yes, except Git metadata |
| Change other files | No | No |
| Reach the network | Only with `network` | Only with `network` |
| Ask for more | Refused | Refused |

A turn cannot commit. Commit its changes yourself after you read them. The Git metadata of a repository nested below one of the directories is not protected. Temporary files are an exception to the table: Claude's commands can write to their own temporary directory in both modes, and Codex's to `/tmp` and `TMPDIR` with `write`.

- **Credential files.** Neither CLI's tools can read `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.kube`, `~/.docker`, `~/.netrc`, `~/.npmrc`, the logins of `gh`, `git`, `gcloud`, Azure and others, or the CLIs' own logins. `CREDENTIAL_PATHS` in access.luau is the list. A request that names one of them as a directory is invalid.
- **Environment.** The CLI starts without variables whose names look like credentials, such as `GITHUB_TOKEN`, `MY_API_KEY` and `SSH_AUTH_SOCK`, and without the ones that name the agent session the runner was called from. It keeps its own login variables: `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN` and `CLAUDE_CODE_OAUTH_TOKEN` for Claude, `CODEX_API_KEY` and `CODEX_ACCESS_TOKEN` for Codex. Its commands do not see those. A login through a cloud provider needs its variables in `keep_env`.
- **Settings.** With `none`, no hooks, MCP servers, account connectors, rules or instruction files such as `CLAUDE.md` and `AGENTS.md` load, and neither does the model in your settings. Two exceptions: Codex always reads your own `~/.codex/AGENTS.md`, because it has no option against it, and an organization's managed settings still apply.

This is a safer default, not a security boundary. These stay open:

- Every other file your user can read, such as `.env` files, shell history and browser profiles. Claude's file tools stay in the listed directories with `none`, and its commands do not.
- A variable that a shell startup file exports. Commands on both CLIs can read those files and run them.
- A credential in a variable with an ordinary name, or inside a URL such as `HTTPS_PROXY`.
- The macOS keychain.
- With `user` or `project`, your configuration can undo the table. Hooks, MCP servers and connectors run outside the sandbox with your access. In your Claude settings, a command that `sandbox.excludedCommands` and an allow rule both match also does, with your login variables, even with `read`. `sandbox.filesystem.allowRead` can open credential files again, and `allowWrite` can add writable paths, as `writable_roots` can for Codex.
- With `network`, Codex's commands on Linux can reach servers on your own machine. Claude's cannot.
- What the agent reads goes to its provider.

**Requirements.** Claude Code 2.1.341 or later, because an older one ignores settings it does not know. On Linux its sandbox needs `bwrap` and `socat`. Codex refuses a setting it does not know. It was checked with 0.170.0, 0.176.0 and 0.180.0.

### Check it with your own CLI

[access-check.luau](access-check.luau) asks the real CLI to try a write in the project, one outside it, one to Git metadata, a network request and a read of a credential file. It takes three short turns on your account and exits with status 1 when a result differs from the table.

```sh
runner=crates/fino/examples/agent-runner
target/debug/fino "$runner/access-check.luau" "$PWD/target/debug/fino" "$PWD/$runner" codex
```

## Result

A successful fixture run returns these fields.

```json
{"error":null,"exit_code":0,"provider":"codex","status":"ok","text":"fixture answer"}
```

- `status` is `ok`, `timeout`, or `error`. Success requires complete prompt transfer, a provider completion event and exit code zero. A Codex reconnect event can precede a successful completion.
- `text` holds the latest complete top-level assistant text seen so far, or an empty string. Claude's successful result supplies its final text. Codex supplies text in completed agent-message items. Intermediate text survives errors and deadlines. Incomplete JSON records at the deadline are discarded. A valid last record may end at EOF without a newline.
- `exit_code` is the child's observed numeric exit code. It is null when the runner has no numeric exit code, including signal termination.
- `error` is null on success and otherwise holds a code from the table below. `provider` is null for invalid requests.

| Error code | Meaning |
| --- | --- |
| `invalid_request` | An argument or request file is missing, unreadable, larger than 1 MiB, or invalid. Also when `HOME` is not set, or when `CLAUDE_CONFIG_DIR` or `CODEX_HOME` names a missing directory. |
| `unsupported_version` | Claude Code is older than 2.1.341, or its version could not be read within 10 seconds. |
| `not_started` | The provider failed before it started the turn. It refused an option or has no working sandbox. Run it by hand to see its message. |
| `obsolete_timeout_ms` | The request contains `timeout_ms`. Use `timeout` in seconds, even when supplying a fraction. |
| `spawn_failed` | The provider process could not start. |
| `process_io` | A process operation or scope cleanup failed. The provider's stderr is drained and discarded. |
| `deadline_exceeded` | The deadline expired while running or draining the provider. |
| `output_limit` | A stdout record exceeded 1 MiB or total stdout exceeded 8 MiB. The runner cancels the process scope. |
| `invalid_stream` | Stdout contained invalid JSON or an invalid event the runner uses. |
| `provider_failed` | A provider event reported failure, for example because the CLI is not logged in. |
| `child_exit` | The provider exited unsuccessfully. |
| `prompt_incomplete` | The provider closed stdin before the runner transferred the prompt. |
| `missing_completion` | The provider exited without its completion event. |

The launcher writes one complete JSON line to stdout and then exits with the status below. The JSON field `exit_code` describes the provider process.

| Launcher status | Meaning |
| --- | --- |
| 0 | The turn succeeded. |
| 2 | The request was invalid or used the obsolete timeout field, or the CLI is too old. |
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

The last command prints `agent runner fixtures passed for source and standalone`. It checks the arguments and environment that each CLI receives for `read` and `write`, the launcher exit statuses and JSON fields for both protocols, including malformed requests and streams, oversized stdout, partial text retained on fractional deadlines, and direct-child cleanup. For each provider and entry point, a FIFO witnesses descendant cleanup after a timeout, after the direct provider has exited, and after a SIGTERM sent to the launcher started by the verifier. Add `access` as a third argument to check only the arguments and environment. Both entry points use deterministic shell fixtures and synthetic input.
