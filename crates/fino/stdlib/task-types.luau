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

export type Clock = {
    read now: () -> number,
    read wait_until: (deadline: number) -> (),
    read with_resources: (((unknown) -> Status) -> Status)?,
    read with_timeout: WithTimeout?,
}

export type Context = {read task: Clock}

return {}
