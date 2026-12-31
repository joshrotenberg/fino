# Run two agents side by side in Rex

[Rex](https://www.superlogical.com/rex/docs/automate/cli) is a terminal whose sessions, splits and programs can be driven with its `rex` command. `rex.luau` wraps the few commands that a script needs to start programs in one session and wait for the [status](https://www.superlogical.com/rex/docs/build/program-status) they report. `duo.luau` uses it to give Claude Code and Codex one review job each.

```sh
fino crates/fino/examples/rex-duo/duo.luau "$PWD"
```

This starts both agents, on your accounts, in the directory you name. It prints the session to open in Rex, says when an agent needs you, and prints each answer when it is ready. An optional second argument is a time limit in seconds, 1800 by default. The agents write their answers to `.duo/claude.md` and `.duo/codex.md` in that directory, because text on a screen is wrapped and scrolls away. The session stays open afterwards.

## The library

```luau
local rex = require("./rex")

task.scope(ctx, function(scope)
    local session = rex.open(ctx, scope, {cwd = cwd, command = {"claude", first}})
    local other = session.split({cwd = cwd, command = {"codex", second}})
    local event = session.wait(600, function(event)
        return event.block == other and event.state ~= "working"
    end)
    if event ~= nil then
        print(event.state, event.message)
    end
    session.detach()
end)
```

- `rex.open(ctx, scope, {command, cwd?})` opens a session with one program, and raises when that program ends at once. `session.first` is its block, which is what Rex calls a terminal in a session.
- `session.split({command, cwd?, beside?, direction?})` starts another program and returns its block. `direction` is `"right"`, the default, or `"below"`.
- `session.wait(seconds, accept)` returns the next event that `accept` takes, or `nil` when the time is up. Events that `accept` refuses are dropped.
- `session.capture(block)` returns the text on a terminal.
- `session.detach()` stops listening and leaves the session open. `session.close()` also ends the session and its programs. Call one of them, because the scope waits for the listener.

An event has a `block`, a `state`, and `kind`, `message` and `app` where the program gave them. `state` is `idle`, `working`, `blocked`, `done` or `error` as reported, or `exited` when the program ended, with an `exit_code` where Rex gave one. Only the status of a program itself is reported, not that of its subtasks.

## How a report is not missed

`rex events` prints what happens from the moment it listens, and does not say when that is. So `session.wait` also asks for the current status of each block and for the list of blocks, at once and then every 2 seconds. What the events have not shown half a second later is delivered as an event of its own. No report arrives twice, and none arrives after a newer one of the same block. Two kinds are lost:

- Of the reports from before `rex events` listened, at most the last arrives, and only if a look sees it before the next report or the end of the program.
- If the events are more than half a second behind, reports older than one that a look delivered are dropped. That can be Rex, or a task of the script that computes or calls `process.run` in a loop without a `scope.wait` of some milliseconds.

A program that ends takes its block with it. A block that is gone from the list has `exited`. If `rex events` ends while the session is still there, `session.wait` raises an error with its message.

## Limits

- An agent that sends no status only shows up when it exits. [Which agents send it](../agent-status/README.md)
- The output of `rex split`, `rex block ls` and `rex events` is that of Rex 1.0.1, API revision 31, on macOS. The event for an exit follows the documentation. The result of `program_status` is a guess: an object with a list named `records`. `duo.luau` has not been run in Rex with real agents yet. [#326](https://github.com/joshrotenberg/fino/issues/326)

The [integration test](../../tests/rex_duo.rs) runs both scripts with [`stand-in/rex`](stand-in/rex), a shell script that prints JSON of these shapes for the commands used here.
