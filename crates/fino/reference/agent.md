Start, follow and stop coding-agent runs through a provider that the host program supplies. The standard `fino` command supplies none, so these functions need a program that embeds Fino.

The module contains one function, `agent.connect`, and the types that a provider and a script agree on. It does not start an agent itself. The provider does the work, and its functions raise errors of their own. The descriptions below are the contract that a provider must keep. Fino does not check it.

A run is one turn of an agent: a prompt and everything that happens until the agent finishes. A session keeps an agent available so that later runs can continue the conversation. `start` gives a run without a session, and `spawn` gives both.

## connect

Returns the provider in `ctx.agent`. Raises `host does not provide an agent provider` when there is none, which is always so with the standard `fino` command.

`ctx.agent` is not part of `host.Context`, so a strict script casts its context: `agent.connect(ctx :: agent.Context)`.

A script can also pass a table of its own as `ctx`. The example does this to try the code that follows a run without a real agent.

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

```text
text	All tests pass.
succeeded
false
```

## type Provider

The functions that a host program supplies to run agents.

- `start(request)`: starts a run without a session and returns it at once.
- `spawn(request)`: creates a session, starts its first run, and returns both.
- `list_sessions`: returns the sessions that have not been released.
- `follow_up(session_id, turn)`: starts another run in a session that has no active run. The result says whether it started.
- `read_events(run_id, cursor)`: returns the next events of a run after `cursor`. Start with 0, then pass the `cursor` of the last page. An empty page means that nothing is new, not that the run has ended. Reading does not remove events. Raises for an unknown run or an invalid cursor.
- `interrupt(run_id)`: asks a run to stop. Other runs continue. Keep reading events until the one with the kind `"finished"`.
- `release(session_id)`: closes a session that has no active run. The events of its runs stay readable.

## type Turn

What to ask an agent.

- `prompt`: the instruction.
- `timeout_ms`: the time limit for the run in milliseconds. The provider sets the default.

## type Request

What to ask an agent in a new run or session.

- `profile`: the name of a configuration that the provider knows, such as a model and its permissions. The provider sets the default.

## type Run

One turn of an agent.

- `id`: identifies the run for `read_events` and `interrupt`.
- `session_id`: the session that the run belongs to, or `nil` for a run from `start`.

## type Session

An agent that can take more than one turn.

- `id`: identifies the session for `follow_up` and `release`.
- `provider`: the name of the provider.
- `active_run_id`: the run that has not finished yet, or `nil`.

## type Outcome

How a run ended. Check `state` first: `"succeeded"` comes with the final `text`, `"failed"` comes with a `message`, and `"cancelled"` comes with nothing else.

## type Event

Something that happened in a run. Every event has the `run_id` and a `sequence` number that counts up from 1 within the run. Check `kind` for the rest:

`"started"` is the first event. `"text"` carries the next piece of the answer in `delta`. `"tool"` reports a tool that the agent uses, once with the `phase` `"started"` and once with `"completed"`, both with the same `call_id`. `"finished"` carries the `outcome` and is the last event of the run.

## type EventPage

Some events of one run.

- `events`: the events in order. It can be empty.
- `cursor`: the value to pass to the next `read_events`. It is the `sequence` of the last event, or the cursor you passed when the page is empty.

## type FollowUp

The result of `follow_up`. The `kind` is `"started"` with the new `run`, `"busy"` when the session still has an active run, or `"unknown_session"`.

## type Interrupt

The result of `interrupt`: `"requested"` when the run was asked to stop, `"settled"` when it had already finished, or `"unknown_run"`.

## type Release

The result of `release`: `"released"`, `"busy"` when the session still has an active run, or `"unknown_session"`.
