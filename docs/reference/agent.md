<!-- Generated from crates/fino/reference/agent.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# agent

Start, follow and stop coding-agent runs through a provider that the host program supplies. The standard `fino` command supplies none, so these functions need a program that embeds Fino.

```luau
local agent = require("@fino/agent")
```

The module contains one function, `agent.connect`, and the types that a provider and a script agree on. It does not start an agent itself. The provider does the work, and its functions raise errors of their own. The descriptions below are the contract that a provider must keep. Fino does not check it.

A run is one turn of an agent: a prompt and everything that happens until the agent finishes. A session keeps an agent available so that later runs can continue the conversation. `start` gives a run without a session, and `spawn` gives both.

- [`agent.connect`](#agentconnect): Returns the provider in `ctx.agent`.
- Types: [`Provider`](#type-provider), [`Request`](#type-request), [`Run`](#type-run), [`Session`](#type-session), [`Turn`](#type-turn), [`FollowUp`](#type-followup), [`EventPage`](#type-eventpage), [`Interrupt`](#type-interrupt), [`Release`](#type-release), [`Event`](#type-event), [`Outcome`](#type-outcome)

## agent.connect

```luau
agent.connect(ctx: Context): Provider
```

Returns the provider in `ctx.agent`. Raises `host does not provide an agent provider` when there is none, which is always so with the standard `fino` command.

`ctx.agent` is not part of `host.Context`, so a strict script casts its context: `agent.connect(ctx :: agent.Context)`.

A script can also pass a table of its own as `ctx`. The example does this to try the code that follows a run without a real agent.

Example:

```luau
--!strict
-- fino: script
local agent = require("@fino/agent")

local function follow(client: agent.Provider, prompt: string): string
    local run = client.start({prompt = prompt})
    local cursor = 0
    while true do
        local page = client.read_events(run.id, cursor)
        cursor = page.cursor
        for _, event in page.events do
            if event.kind == "text" then
                print("text", event.delta)
            elseif event.kind == "finished" then
                return event.outcome.state
            end
        end
    end
end

local function unused(): any
    error("not part of this example")
end
local fake: agent.Provider = {
    start = function(request)
        return {id = "run-1"}
    end,
    read_events = function(run_id, cursor)
        local events: {agent.Event} = {
            {kind = "started", run_id = run_id, sequence = 1},
            {kind = "text", run_id = run_id, sequence = 2, delta = "All tests pass."},
            {kind = "finished", run_id = run_id, sequence = 3, outcome = {
                state = "succeeded", text = "All tests pass.",
            }},
        }
        local event = events[cursor + 1]
        return {events = {event}, cursor = cursor + 1}
    end,
    spawn = unused,
    list_sessions = unused,
    follow_up = unused,
    interrupt = unused,
    release = unused,
}
print(follow(agent.connect({agent = fake}), "Run the tests"))

print((pcall(agent.connect, {agent = nil})))
```

Output:

```text
text	All tests pass.
succeeded
false
```

## Types

### type Provider

The functions that a host program supplies to run agents.

Type name in a script: `agent.Provider`.

- `read Provider.start(request: Request): Run`: starts a run without a session and returns it at once.
- `read Provider.spawn(request: Request): (Session, Run)`: creates a session, starts its first run, and returns both.
- `read Provider.list_sessions(): {Session}`: returns the sessions that have not been released.
- `read Provider.follow_up(session_id: string, turn: Turn): FollowUp`: starts another run in a session that has no active run. The result says whether it started.
- `read Provider.read_events(run_id: string, cursor: number): EventPage`: returns the next events of a run after `cursor`. Start with 0, then pass the `cursor` of the last page. An empty page means that nothing is new, not that the run has ended. Reading does not remove events. Raises for an unknown run or an invalid cursor.
- `read Provider.interrupt(run_id: string): Interrupt`: asks a run to stop. Other runs continue. Keep reading events until the one with the kind `"finished"`.
- `read Provider.release(session_id: string): Release`: closes a session that has no active run. The events of its runs stay readable.

### type Request

What to ask an agent in a new run or session.

Type name in a script: `agent.Request`.

It also has every member of `Turn`.

- `read profile: string?`: the name of a configuration that the provider knows, such as a model and its permissions. The provider sets the default.

### type Run

One turn of an agent.

Type name in a script: `agent.Run`.

- `read id: string`: identifies the run for `read_events` and `interrupt`.
- `read session_id: string?`: the session that the run belongs to, or `nil` for a run from `start`.

### type Session

An agent that can take more than one turn.

Type name in a script: `agent.Session`.

- `read id: string`: identifies the session for `follow_up` and `release`.
- `read provider: string`: the name of the provider.
- `read active_run_id: string?`: the run that has not finished yet, or `nil`.

### type Turn

What to ask an agent.

Type name in a script: `agent.Turn`.

- `read prompt: string`: the instruction.
- `read timeout_ms: number?`: the time limit for the run in milliseconds. The provider sets the default.

### type FollowUp

```luau
type FollowUp =
    | {read kind: "started", read run: Run}
    | {read kind: "busy"}
    | {read kind: "unknown_session"}
```

The result of `follow_up`. The `kind` is `"started"` with the new `run`, `"busy"` when the session still has an active run, or `"unknown_session"`.

Type name in a script: `agent.FollowUp`.

### type EventPage

Some events of one run.

Type name in a script: `agent.EventPage`.

- `read events: {Event}`: the events in order. It can be empty.
- `read cursor: number`: the value to pass to the next `read_events`. It is the `sequence` of the last event, or the cursor you passed when the page is empty.

### type Interrupt

```luau
type Interrupt = "requested" | "settled" | "unknown_run"
```

The result of `interrupt`: `"requested"` when the run was asked to stop, `"settled"` when it had already finished, or `"unknown_run"`.

Type name in a script: `agent.Interrupt`.

### type Release

```luau
type Release = "released" | "busy" | "unknown_session"
```

The result of `release`: `"released"`, `"busy"` when the session still has an active run, or `"unknown_session"`.

Type name in a script: `agent.Release`.

### type Event

```luau
type Event =
    | ({read run_id: string, read sequence: number} & {read kind: "started"})
    | ({read run_id: string, read sequence: number} & {read kind: "text", read delta: string})
    | ({read run_id: string, read sequence: number} & {read kind: "tool", read call_id: string, read name: string, read phase: "started" | "completed"})
    | ({read run_id: string, read sequence: number} & {read kind: "finished", read outcome: Outcome})
```

Something that happened in a run. Every event has the `run_id` and a `sequence` number that counts up from 1 within the run. Check `kind` for the rest:

`"started"` is the first event. `"text"` carries the next piece of the answer in `delta`. `"tool"` reports a tool that the agent uses, once with the `phase` `"started"` and once with `"completed"`, both with the same `call_id`. `"finished"` carries the `outcome` and is the last event of the run.

Type name in a script: `agent.Event`.

### type Outcome

```luau
type Outcome =
    | {read state: "succeeded", read text: string}
    | {read state: "failed", read message: string}
    | {read state: "cancelled"}
```

How a run ended. Check `state` first: `"succeeded"` comes with the final `text`, `"failed"` comes with a `message`, and `"cancelled"` comes with nothing else.

Type name in a script: `agent.Outcome`.

## Context types

`host.Context`, the type of `ctx` from `host.arguments(...)`, has no `agent` field. The `fino` command does not supply it, only a program that embeds Fino can.

These types need it. A strict script names one with a cast, such as `ctx :: agent.Context`.

- `Context`: `ctx.agent.start`, `ctx.agent.spawn`, `ctx.agent.list_sessions`, `ctx.agent.follow_up`, `ctx.agent.read_events`, `ctx.agent.interrupt`, `ctx.agent.release`
