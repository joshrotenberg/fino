# Read agent status from a terminal

A program can tell its terminal that it is working, blocked or done. Claude Code does, and [Codex added it](https://github.com/openai/codex/pull/54114). They send OSC 7501, the [program status sequence](https://www.superlogical.com/rex/docs/build/program-status). This example hosts such a program with `process.spawn_pty` and reads its status, without matching text on its screen. It needs macOS or Linux.

```sh
fino crates/fino/examples/agent-status/main.luau 600 claude "Review the last commit"
```

The first argument is a time limit in seconds. Each report is one line with four fields, separated by tabs: state, subtask, kind and message.

```text
working			Reading files
blocked		permission	trust this folder
```

The script stops the program at the first `done`, `error` or `blocked` of the program itself. A subtask has a name in the second field and does not stop it. Two more lines are possible:

| Line | Meaning |
| --- | --- |
| `exited`, status | The program ended by itself |
| `timeout` | The time limit passed, or a background process of the program kept the terminal open |

Both add `no status reported` when the program sent none. A program without support for the sequence ends this way.

## Answer in the order of the questions

A program first asks whether the terminal reads status (`OSC 7501 ; ? ST`), then asks for its device attributes (`CSI c`), which every terminal answers. If the device attributes come first, it concludes that status is not supported and never reports. `status.luau` returns both questions as events in the order they arrive, so answer them in that order.

Checked by hand on Linux with Claude Code 2.1.358: this example printed `working` and `done` for a prompt, and `blocked` for a folder that was not trusted yet. Codex and macOS were not checked with a real agent. Inside tmux 3.4, Claude Code asked and then sent no status, because tmux answers for itself.

## Files

- [`status.luau`](status.luau): the decoder. It takes chunks of any size and drops reports that break the protocol.
- [`main.luau`](main.luau): the command above.
- [`status.test.luau`](status.test.luau): decoder tests, run with `fino test`.
- [`program.sh`](program.sh): a scripted program for the [integration test](../../tests/agent_status.rs), so that it needs no agent or account.
