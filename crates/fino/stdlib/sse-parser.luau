--!strict
-- Static signature for the native event-stream decoder.
export type Event = {read event: string, read data: string, read id: string}
export type Decoder = {
    read push: (Decoder, chunk: string) -> (),
    read next: (Decoder) -> Event?,
    read last_event_id: (Decoder) -> string,
    read retry_ms: (Decoder) -> number?,
    read discard: (Decoder) -> (),
}

local function new(): Decoder
    error("native event-stream decoder")
end

return {new = new}
