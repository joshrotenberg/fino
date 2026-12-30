<!-- Generated from crates/fino/reference/sse-parser.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# sse-parser

Decodes the text of an event stream for `@fino/sse`. Use `@fino/sse` to read events from a server.

```luau
local sse_parser = require("@fino/sse-parser")
```

## sse_parser.new

```luau
sse_parser.new(): Decoder
```

## Types

### type Decoder

```luau
type Decoder = {
    read push: (Decoder, chunk: string) -> (),
    read next: (Decoder) -> Event?,
    read last_event_id: (Decoder) -> string,
    read retry_ms: (Decoder) -> number?,
    read discard: (Decoder) -> (),
}
```

### type Event

```luau
type Event = {read event: string, read data: string, read id: string}
```

The [sse](sse.md) page describes the types that its functions use.
