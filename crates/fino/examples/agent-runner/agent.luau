--!strict
-- Types for a provider of one-shot runs and resident sessions.
-- The contract is in docs/agent-provider.md. run.luau has its own, smaller types.

export type Turn = {
    read prompt: string,
    -- Seconds, with fractions. The provider sets the default.
    read timeout: number?,
}
export type Request = Turn & {read profile: string?}
export type Run = {read id: string, read session_id: string?}
export type Session = {
    read id: string,
    read provider: string,
    read active_run_id: string?,
}
export type Outcome =
    {read state: "succeeded", read text: string}
    | {read state: "failed", read message: string}
    | {read state: "cancelled"}

type EventKey = {read run_id: string, read sequence: number}
export type Event =
    (EventKey & {read kind: "started"})
    | (EventKey & {read kind: "text", read delta: string})
    | (EventKey & {
        read kind: "tool",
        read call_id: string,
        read name: string,
        read phase: "started" | "completed",
    })
    | (EventKey & {read kind: "finished", read outcome: Outcome})
export type EventPage = {read events: {Event}, read cursor: number}
export type FollowUp =
    {read kind: "started", read run: Run}
    | {read kind: "busy"}
    | {read kind: "unknown_session"}
export type Interrupt = "requested" | "settled" | "unknown_run"
export type Release = "released" | "busy" | "unknown_session"

export type Provider = {
    read start: (Request) -> Run,
    read spawn: (Request) -> (Session, Run),
    read list_sessions: () -> {Session},
    read follow_up: (string, Turn) -> FollowUp,
    read read_events: (string, number) -> EventPage,
    read interrupt: (string) -> Interrupt,
    read release: (string) -> Release,
}
export type Context = {read agent: Provider?}

local function connect(ctx: Context): Provider
    return assert(ctx.agent, "host does not provide an agent provider")
end

return {connect = connect}
