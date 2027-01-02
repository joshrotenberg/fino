<!-- Generated from crates/fino/reference/toml.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# toml

Read and write TOML documents.

```luau
local toml = require("@fino/toml")
```

Tables become Luau tables with string keys, and arrays become tables with number keys. Some values need care:

- An empty array and an empty table both decode to an empty Luau table. Fino remembers which tables came from arrays, so `toml.encode`, `json.encode` and `yaml.encode` write `[]` or `{}` correctly. `json.is_array` from `@fino/json` tells which one a table is.
- TOML has no null. A missing key reads as `nil`.
- Dates and times decode to strings. Use `toml.datetime` to write one.
- Whole numbers beyond plus or minus 9007199254740991 raise an error in `toml.decode`.

Decoding and encoding each work on whole documents up to 4 MiB. Values nest up to 64 levels. Comments and layout are not kept when a document is decoded and encoded again.

- [`toml.decode`](#tomldecode): Parses a TOML document and returns it as a table.
- [`toml.encode`](#tomlencode): Returns `document` as TOML text.
- [`toml.array`](#tomlarray): Returns a copy of `values` that always encodes as an array.
- [`toml.datetime`](#tomldatetime): Returns a value that `toml.encode` writes as a date or time without quotes.
- Types: [`Document`](#type-document), [`Value`](#type-value), [`Input`](#type-input), [`InputValue`](#type-inputvalue), [`DateTime`](#type-datetime)

## toml.decode

```luau
toml.decode(text: string): Document
```

Parses a TOML document and returns it as a table. An empty document gives an empty table.

A date or time becomes a string with the exact text from the document, such as `"2026-01-02"`. It is then the same as a quoted string, so encoding it again writes quotes. A float such as `1.0` becomes the number `1`, and encoding it again writes the integer `1`. The floats `inf` and `nan` are accepted.

The values have the type `toml.Value`. In strict mode, check the type or cast the result, as the example does.

Raises an error with the line and column for text that is not valid TOML, for a repeated key, for a float that is out of range and for a whole number beyond plus or minus 9007199254740991. It also raises for text that is not UTF-8 or is too large, and for a document with more than 250,000 tables and arrays. A table counts each time that a header or a dotted key names it. Quote a larger number in the document to read it as text.

Example:

```luau
--!strict
local toml = require("@fino/toml")

type Config = {name: string, released: string, tags: {string}, server: {port: number}}
local config = (toml.decode([[
name = "demo"
released = 2026-01-02
tags = []

[server]
port = 8080
]]) :: any) :: Config
print(config.name, config.released, #config.tags, config.server.port)

local ok, message = pcall(toml.decode, "id = 9007199254740992")
print(ok, message)
```

Output:

```text
demo	2026-01-02	0	8080
false	toml.decode: line 1, column 6: integer exceeds the safe Luau range
```

## toml.encode

```luau
toml.encode(document: Input): string
```

Returns `document` as TOML text. Each top-level key starts a new line. Nested tables are written inline, as `{port = 8080}`, and not as `[server]` sections. Strings with line breaks use the multi-line form. An empty document gives an empty string.

A table with the keys `1` to `n` becomes an array. An empty table becomes `{}` unless it is marked as a list: `toml.array`, `json.array` and `yaml.array` mark what they return, and `toml.decode`, `json.decode` and `yaml.decode` mark each list that they read. A list keeps its mark when the script empties it. A copy made with `table.clone` loses the mark. A key with the value `nil` is left out. The order of keys is not specified.

A whole number up to plus or minus 9007199254740991 is written as an integer. A larger one is written as a float, such as `9007199254740992.0`.

Raises an error when `document` is not a table with string keys, and for a function, thread, buffer or `json.null`. It also raises for a table that mixes string and number keys or has gaps, a table that contains itself, text that is not UTF-8, more than 64 levels and output over 4 MiB. A document with more than 250,000 tables and arrays is written, but `toml.decode` does not read it. `yaml.null` is an ordinary table, so it is written as `{kind = "null"}`.

Example:

```luau
--!strict
local toml = require("@fino/toml")

print(toml.encode({ports = {8080, 8443}}))
print(toml.encode({server = {host = "localhost"}}))
print(toml.encode({plugins = {}}))

-- Change one value and write the document again.
local config = toml.decode("retries = 3")
config.retries = 5
print(toml.encode(config :: any))
```

Output:

```text
ports = [8080,8443]

server = {host = "localhost"}

plugins = {}

retries = 5

```

## toml.array

```luau
toml.array<T>(values: {T}?): {T}
```

Returns a copy of `values` that always encodes as an array. Pass an empty table, or no argument, to get an empty array. You can add items to the result with `table.insert`. An array that has items does not need this function.

Raises an error when `values` has string keys or gaps, or is not a table.

Example:

```luau
--!strict
local toml = require("@fino/toml")

local tags = toml.array({} :: {string})
print(toml.encode({tags = tags}))
table.insert(tags, "new")
print(toml.encode({tags = tags}))
```

Output:

```text
tags = []

tags = ["new"]

```

## toml.datetime

```luau
toml.datetime(text: string): DateTime
```

Returns a value that `toml.encode` writes as a date or time without quotes. `text` is a TOML date, time, or date and time, with or without an offset: `2026-01-02`, `07:32:00`, `2026-01-02T07:32:00` or `2026-01-02T07:32:00Z`. The text is written exactly as you passed it. Read it back from the `text` field.

Raises an error for text that is not a TOML date or time, and for a date that does not exist.

Example:

```luau
--!strict
local toml = require("@fino/toml")

local released = toml.datetime("2026-01-02")
print(released.text)
print(toml.encode({released = released}))
print(toml.encode({released = "2026-01-02"}))

local ok, message = pcall(toml.datetime, "2026-02-30")
print(ok, message)
```

Output:

```text
2026-01-02
released = 2026-01-02

released = "2026-01-02"

false	toml.datetime: invalid date, expected day between 01 and 28
```

## Types

### type Document

```luau
type Document = {[string]: Value?}
```

A decoded TOML document or table. A key that is not in the document reads as `nil`.

Type name in a script: `toml.Document`.

### type Value

```luau
type Value = boolean | number | string | {Value} | Document
```

Any value that `toml.decode` can return. Dates and times are strings.

Type name in a script: `toml.Value`.

### type Input

```luau
type Input = {read [string]: InputValue?}
```

A table that `toml.encode` accepts as a document or as a table inside one.

Type name in a script: `toml.Input`.

### type InputValue

```luau
type InputValue =
    | boolean
    | number
    | string
    | DateTime
    | {read [number]: InputValue}
    | Input
```

Any value that can appear inside a document passed to `toml.encode`.

Type name in a script: `toml.InputValue`.

### type DateTime

A date or time from `toml.datetime`. `toml.decode` never returns one.

Type name in a script: `toml.DateTime`.

- `read text: string`: the text passed to `toml.datetime`. It cannot be changed.
