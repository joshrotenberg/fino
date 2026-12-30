<!-- Generated from crates/fino/reference/jsonrpc.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# jsonrpc

Encode, decode and validate JSON-RPC 2.0 messages.

```luau
local jsonrpc = require("@fino/jsonrpc")
```

JSON-RPC is a format for calling functions of another program with JSON text. This module turns messages into text and back. It does not send them, choose IDs or match a response to its request. Send the text over a pipe, a TCP connection or HTTP.

There are three kinds of message:

- A request has `method` and `id`, and expects a response.
- A notification has `method` and no `id`, and gets no response.
- A response has the `id` of the request and either `result` or `error`.

Batches, which are arrays of messages, are not supported.

- [`jsonrpc.encode`](#jsonrpcencode): Returns `message` as one line of JSON text, without a line break at the end.
- [`jsonrpc.decode`](#jsonrpcdecode): Parses one message and checks it against the rules listed under `jsonrpc.encode`.
- Types: [`Message`](#type-message), [`Error`](#type-error)

## jsonrpc.encode

```luau
jsonrpc.encode(message: unknown): string
```

Returns `message` as one line of JSON text, without a line break at the end. Set `jsonrpc = "2.0"` yourself. The order of the keys is not specified.

Raises `Invalid Request (-32600)` when the message does not follow the rules:

- `jsonrpc` must be `"2.0"`.
- `id` must be a string, a whole number up to plus or minus 9007199254740991, or `json.null`.
- With `method`, `params` must be a table when it is present, and `result` and `error` must be absent.
- Without `method`, `id` and exactly one of `result` and `error` must be present, and `params` must be absent. An `error` needs a whole number `code` and a string `message`.

A field that is `nil` is absent, so write `result = json.null` for a call that returns nothing. An empty table becomes the object `{}`. Use `json.array()` for an empty list of parameters. Other keys are kept. Values that JSON cannot hold raise the errors of `json.encode`.

Example:

```luau
--!strict
local json = require("@fino/json")
local jsonrpc = require("@fino/jsonrpc")

local text = jsonrpc.encode({jsonrpc = "2.0", id = 1, method = "add", params = {2, 3}})
local request = json.decode(text) :: jsonrpc.Message
print(request.id, request.method, json.encode(request.params))

print(pcall(function()
    return #jsonrpc.encode({jsonrpc = "2.0", id = 1, result = json.null})
end))

local ok, message = pcall(jsonrpc.encode, {jsonrpc = "2.0", id = 1})
print(ok, string.split(tostring(message), "\n")[1])
```

Output:

```text
1	add	[2,3]
true	38
false	Invalid Request (-32600)
```

## jsonrpc.decode

```luau
jsonrpc.decode(text: string): (Message?, Error?)
```

Parses one message and checks it against the rules listed under `jsonrpc.encode`. Returns the message, or `nil` and an error. Text that is not a valid message does not raise, so a server can go on after it.

The returned error has one of these codes:

- `-32700`: the text is not valid JSON, or is larger than 16 MiB.
- `-32600`: it is JSON but not a valid message. A batch gives this code too. So does a response with both `result` and `"error": null`, because `null` counts as present.
- `-32000`: the message is valid but holds a value that Luau cannot represent, such as a whole number beyond plus or minus 9007199254740991.

`null` becomes `json.null`, so an `id` that was sent as `null` is `json.null` and an absent one is `nil`.

This example is the core of a server. It takes the text of one message and returns the text to send back. A notification and a response get no answer. It checks the parameters before it uses them, because an error here would stop the server.

Example:

```luau
--!strict
local json = require("@fino/json")
local jsonrpc = require("@fino/jsonrpc")

local function add(params: unknown): number?
    if type(params) ~= "table" then
        return nil
    end
    local numbers = params :: {[unknown]: unknown}
    local a, b = numbers[1], numbers[2]
    return if type(a) == "number" and type(b) == "number" then a + b else nil
end

local function answer(text: string): string?
    local message, problem = jsonrpc.decode(text)
    if message == nil then
        return jsonrpc.encode({jsonrpc = "2.0", id = json.null, error = problem})
    elseif message.method == nil then
        print("response", message.id)
        return nil
    elseif message.id == nil then
        print("notification", message.method)
        return nil
    end
    local reply: jsonrpc.Message = {jsonrpc = "2.0", id = message.id}
    if message.method == "add" then
        reply.result = add(message.params)
        if reply.result == nil then
            reply.error = {code = -32602, message = "Invalid params"}
        end
    else
        reply.error = {code = -32601, message = "Method not found"}
    end
    return jsonrpc.encode(reply)
end

for _, text in {
    '{"jsonrpc": "2.0", "id": 1, "method": "add", "params": [2, 3]}',
    '{"jsonrpc": "2.0", "id": 2, "method": "add"}',
    '{"jsonrpc": "2.0", "id": "b", "method": "divide"}',
    '{"jsonrpc": "2.0", "method": "log", "params": {"text": "hi"}}',
    '{"jsonrpc": "2.0", "id": 9, "result": 5}',
    '{"jsonrpc": ',
} do
    local reply = answer(text)
    if reply ~= nil then
        local message = jsonrpc.decode(reply)
        assert(message ~= nil)
        local failure = message.error
        if failure ~= nil then
            print(message.id == json.null, failure.code, failure.message)
        else
            print(message.id, message.result)
        end
    end
end
```

Output:

```text
1	5
false	-32602	Invalid params
false	-32601	Method not found
notification	log
response	9
true	-32700	Parse error
```

## Types

### type Message

A request, notification or response. `fino check` does not know which fields belong together, so look at `method` first and then at `error`.

Type name in a script: `jsonrpc.Message`.

- `jsonrpc: "2.0"`: always `"2.0"`.
- `id: unknown?`: the ID that links a response to its request, or `nil` in a notification.
- `method: string?`: the name of the function to call, or `nil` in a response.
- `params: unknown?`: the arguments, as an array or an object, or `nil`. Check their types before you use them.
- `result: unknown?`: the value that a successful call returned, or `nil`. A call that returned nothing has `json.null`.
- `error: Error?`: what went wrong, or `nil` when the call succeeded.

### type Error

A failed call, in `Message.error`, or the second result of `jsonrpc.decode`.

Type name in a script: `jsonrpc.Error`.

- `code: number`: a whole number. The specification reserves -32768 to -32000. Among them are `-32601` for an unknown method, `-32602` for wrong parameters and `-32603` for an internal error.
- `message: string`: a short description.
- `data: unknown?`: more details, in any form, or `nil`. `jsonrpc.decode` never sets it on its own errors.
