<!-- Generated from crates/fino/reference/agent.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# agent

Start, follow and stop coding-agent runs through a provider that the host program supplies. The standard `fino` command supplies none, so these functions need a program that embeds Fino.

```luau
local agent = require("@fino/agent")
```

- [`agent.connect`](#agentconnect)
- Types: [`Provider`](#type-provider), [`Request`](#type-request), [`Run`](#type-run), [`Session`](#type-session), [`Turn`](#type-turn), [`FollowUp`](#type-followup), [`EventPage`](#type-eventpage), [`Interrupt`](#type-interrupt), [`Release`](#type-release), [`Event`](#type-event), [`Outcome`](#type-outcome)

## agent.connect

```luau
agent.connect(ctx: Context): Provider
```

Not described yet.

## Types

### type Provider

Not described yet.

Type name in a script: `agent.Provider`.

- `Provider.start(arg1: Request): Run`
- `Provider.spawn(arg1: Request): (Session, Run)`
- `Provider.list_sessions(): {Session}`
- `Provider.follow_up(arg1: string, arg2: Turn): FollowUp`
- `Provider.read_events(arg1: string, arg2: number): EventPage`
- `Provider.interrupt(arg1: string): Interrupt`
- `Provider.release(arg1: string): Release`

### type Request

Not described yet.

Type name in a script: `agent.Request`.

It also has every member of `Turn`.

- `profile: string?`

### type Run

Not described yet.

Type name in a script: `agent.Run`.

- `id: string`
- `session_id: string?`

### type Session

Not described yet.

Type name in a script: `agent.Session`.

- `id: string`
- `provider: string`
- `active_run_id: string?`

### type Turn

Not described yet.

Type name in a script: `agent.Turn`.

- `prompt: string`
- `timeout_ms: number?`

### type FollowUp

```luau
type FollowUp =
    | {read kind: "started", read run: Run}
    | {read kind: "busy"}
    | {read kind: "unknown_session"}
```

Not described yet.

Type name in a script: `agent.FollowUp`.

### type EventPage

Not described yet.

Type name in a script: `agent.EventPage`.

- `events: {Event}`
- `cursor: number`

### type Interrupt

```luau
type Interrupt = "requested" | "settled" | "unknown_run"
```

Not described yet.

Type name in a script: `agent.Interrupt`.

### type Release

```luau
type Release = "released" | "busy" | "unknown_session"
```

Not described yet.

Type name in a script: `agent.Release`.

### type Event

```luau
type Event =
    | ({read run_id: string, read sequence: number} & {read kind: "started"})
    | ({read run_id: string, read sequence: number} & {read kind: "text", read delta: string})
    | ({read run_id: string, read sequence: number} & {read kind: "tool", read call_id: string, read name: string, read phase: "started" | "completed"})
    | ({read run_id: string, read sequence: number} & {read kind: "finished", read outcome: Outcome})
```

Not described yet.

Type name in a script: `agent.Event`.

### type Outcome

```luau
type Outcome =
    | {read state: "succeeded", read text: string}
    | {read state: "failed", read message: string}
    | {read state: "cancelled"}
```

Not described yet.

Type name in a script: `agent.Outcome`.

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `Context`: `ctx.agent.start`, `ctx.agent.spawn`, `ctx.agent.list_sessions`, `ctx.agent.follow_up`, `ctx.agent.read_events`, `ctx.agent.interrupt`, `ctx.agent.release`
