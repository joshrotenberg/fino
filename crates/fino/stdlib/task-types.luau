--!strict
-- The monotonic clock uses seconds relative to a host-chosen origin.
export type Clock = {
    read now: () -> number,
    read wait_until: (deadline: number) -> (),
}

export type Context = {read task: Clock}

return {}
