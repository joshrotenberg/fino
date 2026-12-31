--!strict
-- The monotonic clock uses seconds relative to a host-chosen origin.
export type Status = "completed" | "cancelled"
type Callback = () -> ()
type WithTimeout = <R...>(seconds: number, callback: () -> (R...)) -> (R...)

export type Handle = {read cancel: () -> boolean}
export type Scope = {
    read spawn: (Callback) -> Handle,
    read defer: (Callback) -> Handle,
    read delay: (seconds: number, Callback) -> Handle,
    read wait: (seconds: number?) -> number,
    read cancel: () -> boolean,
    read resource_owner: () -> unknown,
}

export type Channel<T> = {
    read send: (value: T) -> (),
    read next: (timeout: number?, accept: ((T) -> boolean)?) -> (T?, ("timeout" | "closed")?),
    read close: () -> (),
}

-- Optional host wake-ups for tasks that wait on a provider. `arm` registers a
-- waiting slot and reports whether the event has already fired. `wait` returns
-- at the deadline, or sooner with the number of fired slots it stored in `fired`.
-- An omitted deadline waits for an event, and a past one takes a single turn.
-- `disarm` withdraws the slot of a cancelled task, and `pass` offers an event
-- to another waiter when its chosen task was cancelled after `wait` reported
-- it. A host whose events wake one waiter also passes the event on in `disarm`
-- if it had already fired for that slot.
export type Events = {
    read arm: (owner: unknown, event: unknown, slot: number) -> boolean,
    read disarm: (owner: unknown, event: unknown, slot: number) -> (),
    read pass: (event: unknown) -> (),
    read wait: (owner: unknown, deadline: number?, fired: {number}) -> number,
}

export type Clock = {
    read now: () -> number,
    read wait_until: (deadline: number) -> (),
    read with_resources: (((unknown) -> Status) -> Status)?,
    read with_timeout: WithTimeout?,
    read events: Events?,
}

export type Context = {read task: Clock}

return {}
