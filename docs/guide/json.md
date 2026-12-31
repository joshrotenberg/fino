# JSON

`json.decode` turns JSON text into Luau values and `json.encode` does the reverse.

Every function, option and limit: [`json`](../reference/json.md) in the module reference.

## Read a JSON file

The result of `json.decode` has the type `unknown`, because the checker cannot see into the file. State the shape you expect with `::`.

<!-- sample: file=order.json -->

```json
{"customer": "Ada", "items": [{"name": "tea", "count": 2}, {"name": "milk", "count": 1}]}
```

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local json = require("@fino/json")
local ctx = host.arguments(...)

type Item = {name: string, count: number}
type Order = {customer: string, items: {Item}, note: string?}

local order = json.decode(fs.read(ctx, "order.json")) :: Order
print(order.customer, #order.items)
for _, item in order.items do
    print(item.count, item.name)
end
print(order.note)
```

<!-- sample: output -->

```text
Ada	2
2	tea
1	milk
nil
```

`::` only tells the checker what to assume. It does not test the data. For input you do not control, test the fields before you use them.

<!-- sample: name=read-port.luau -->

```luau
--!strict
local json = require("@fino/json")

local function read_port(text: string): number
    local config = json.decode(text)
    assert(type(config) == "table", "the config is not an object")
    local port = (config :: {[string]: unknown}).port
    assert(type(port) == "number", "port must be a number")
    return port
end

print(read_port('{"port": 8080}'))
print(pcall(read_port, '{"port": "high"}'))

local ok, message = pcall(json.decode, "{oops}")
print(ok, message)
```

<!-- sample: output -->

```text
8080
false	/home/ada/demo/read-port.luau:8: port must be a number
false	json.decode: key must be a string at line 1 column 2
```

## Change a JSON file

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local json = require("@fino/json")
local ctx = host.arguments(...)

local order = json.decode(fs.read(ctx, "order.json")) :: {[string]: any}
order.paid = true
table.insert(order.items, {name = "honey", count = 1})
fs.write(ctx, "order.json", json.encode(order) .. "\n")

local saved = json.decode(fs.read(ctx, "order.json")) :: {[string]: any}
print(saved.paid, #saved.items)
```

<!-- sample: output -->

```text
true	3
```

`json.encode` writes one line. The keys of each object are sorted by their UTF-8 bytes, so equal values give the same text, and two versions of a file can be compared line by line after formatting. It has no option for indentation or for another order. To format a file for people, pipe the output into a tool such as `jq`.

## Empty arrays and null

A JSON `null` decodes to the value `json.null`, not to `nil`. Test for it with `value == json.null`.

`@fino/json` works in the CLI, in an embedded Fino module, and in standalone executables. An empty table encodes as `{}`. Use `json.array()` to create an empty array or `json.array(values)` to make a shallow array copy. Decoded arrays retain their array shape when emptied. `json.null` preserves null fields and array positions. Luau `nil` means absence.

```luau
local json = require("@fino/json")
print(json.encode(json.array()))
print(json.encode(json.decode("{}")))
print(json.encode(json.decode("[null,{},[],false]")))
```

<!-- sample: output -->

```text
[]
{}
[null,{},[],false]
```

Objects use UTF-8 string keys and arrays use dense indices starting at 1. The encoder rejects cycles, holes, mixed table keys, invalid UTF-8, and unsupported values. Numbers must be finite. An integer must be within ±9,007,199,254,740,991. A number with a fraction or an exponent, such as `1e22`, uses ordinary floating-point precision at any size. A whole Luau number beyond that range encodes with a fraction or an exponent.

Each operation handles one complete document, up to 16 MiB and 127 nested containers. The checker treats decoded data as `unknown`. Syntax and data errors raise runtime errors. Duplicate object keys use the last value when decoding, and encoded object key order is unspecified. [JSON tests](../../crates/fino/tests/json.rs)
