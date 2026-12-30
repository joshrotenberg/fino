<!-- Generated from crates/fino/reference/jsonrpc.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# jsonrpc

Encode, decode and validate JSON-RPC 2.0 messages.

```luau
local jsonrpc = require("@fino/jsonrpc")
```

- [`jsonrpc.encode`](#jsonrpcencode)
- [`jsonrpc.decode`](#jsonrpcdecode)
- Types: [`Message`](#type-message), [`Error`](#type-error)

## jsonrpc.encode

```luau
jsonrpc.encode(message: unknown): string
```

Not described yet.

## jsonrpc.decode

```luau
jsonrpc.decode(text: string): (Message?, Error?)
```

Not described yet.

## Types

### type Message

Not described yet.

Type name in a script: `jsonrpc.Message`.

- `jsonrpc: "2.0"`
- `id: unknown?`
- `method: string?`
- `params: unknown?`
- `result: unknown?`
- `error: Error?`

### type Error

Not described yet.

Type name in a script: `jsonrpc.Error`.

- `code: number`
- `message: string`
- `data: unknown?`
