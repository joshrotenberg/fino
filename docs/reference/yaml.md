<!-- Generated from crates/fino/reference/yaml.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# yaml

Read and write YAML documents.

```luau
local yaml = require("@fino/yaml")
```

Decoding and encoding each work on one document up to 16 MiB, with up to 64 nested lists and maps. Comments and layout are not kept when a document is decoded and encoded again. `yaml.decode` covers configuration files and leaves out some of YAML: anchors, aliases, explicit tags such as `!!str`, and files with more than one document all raise an error.

Two more limits keep the memory for a large document in bounds:

- A document can have up to 3,000,000 lists, maps and map keys together.
- A list or map in brackets can have about a million numbers or strings, and fewer items in a map or in a list of lists or maps. This limit does not apply to one that starts on the same line as its `key:` in block style. To avoid it, write the outer list or map in block style, with one item on each line. A large document that is all in brackets is often JSON, which `json.decode` reads.

These rules decide the type of a value without quotes:

| YAML | Luau |
| --- | --- |
| `true`, `True`, `TRUE`, `false`, `False`, `FALSE` | boolean |
| `yes`, `no`, `on`, `off` | string |
| `null`, `Null`, `NULL`, `~`, or nothing | `yaml.null` |
| `42`, `010` (ten), `0x1f`, `0o17`, `1.5`, `1e3` | number |
| `2026-01-02`, `12:30:45`, `1_000` | string |
| `[]`, `{}` | an empty table for both |

A value in quotes and a block after a vertical bar or `>` are always strings.

- [`yaml.decode`](#yamldecode): Parses one YAML document and returns its value.
- [`yaml.encode`](#yamlencode): Returns `value` as YAML text that ends with a line break.
- [`yaml.array`](#yamlarray): Returns a copy of `values` that always encodes as a list.
- [`yaml.null`](#yamlnull): Stands for YAML null.
- Types: [`Value`](#type-value), [`Null`](#type-null), [`Mapping`](#type-mapping)

## yaml.decode

```luau
yaml.decode(text: string): Value
```

Parses one YAML document and returns its value. Maps become tables with string keys, and lists become tables with number keys. The document can also be a list or a single value.

An empty list and an empty map both decode to an empty table, and a script cannot tell them apart. Fino remembers which tables came from lists, so `yaml.encode` writes `[]` or `{}` correctly. `json.encode` does not know this and writes `{}` for both.

Map keys are always strings: the key `1` is `"1"` and the key `true` is `"true"`. The merge key `<<` is an ordinary key. Dates stay strings. Null is `yaml.null`, not `nil`.

The result has the type `yaml.Value`. In strict mode, check the type or cast the result, as the example does.

Raises an error with the line and column for text that is not valid YAML, for the features listed above, for a repeated key or a key that is a list or map, for a document or a list or map in brackets with too many items, for `.inf` and `.nan`, for numbers too large for a float, and for whole numbers beyond plus or minus 9007199254740991. Quote a larger number in the document to read it as text. A document that is empty or has only comments raises an error too, and so does text that is not UTF-8 or is too large.

Example:

```luau
--!strict
local yaml = require("@fino/yaml")

type Config = {name: string, released: string, ports: {number}, debug: boolean}
local config = (yaml.decode([[
name: demo
released: 2026-01-02
debug: false
ports:
  - 8080
  - 8443
]]) :: any) :: Config
print(config.name, config.released, config.debug, #config.ports)

local empty = (yaml.decode("list: []\nmap: {}") :: any) :: {list: {string}, map: {[string]: string}}
print(next(empty.list), next(empty.map))

for _, text in {"id: 9007199254740992", "a: 1\na: 2", ""} do
    local ok, message = pcall(yaml.decode, text)
    print(ok, message)
end
```

Output:

```text
demo	2026-01-02	false	2
nil	nil
false	yaml.decode: line 1, column 5: integer exceeds the safe Luau range
false	yaml.decode: line 2, column 1: duplicate mapping key
false	yaml.decode: line 1, column 1: expected one YAML document
```

## yaml.encode

```luau
yaml.encode(value: unknown): string
```

Returns `value` as YAML text that ends with a line break. Each map entry and list item gets its own line, and nested ones are indented by two spaces. Map keys are sorted by their bytes, so the same value always gives the same text. Decoding the text gives the same value again.

A table with string keys becomes a map. A table with the keys `1` to `n` becomes a list. An empty table becomes `{}` unless it came from `yaml.array` or from a list in `yaml.decode`. A copy made with `table.clone` loses that mark. An empty list from `json.decode`, `json.array`, `toml.decode` or `toml.array` is written as `{}` too, because only the module that made it knows that it is a list. Pass it through `yaml.array` to write `[]`. A key with the value `nil` is left out. `yaml.null` is written as `null`.

Text is written without quotes only when parsers of YAML 1.1 and of YAML 1.2 read it as the same text. Words such as `yes`, `off` and `null`, and all text that starts with a digit, a plus or a minus, such as `1.0` or `2026-12-30`, get double quotes. This includes keys: the key `on` becomes `"on"`, which means the same to a parser. Text with line breaks is written as a block after `|`, or in quotes when a block cannot hold it.

A whole number beyond plus or minus 9007199254740991 is written with a fraction, such as `9007199254740992.0`.

Raises an error that names the place of the value, such as `$["jobs"][1]`, for `nil`, a function, thread, buffer or userdata value, for `json.null`, and for `nan` or an infinite number. It also raises for a table that mixes string and number keys or has gaps, a table that contains itself, text that is not UTF-8, more than 64 levels and output over 16 MiB.

Example:

```luau
--!strict
local yaml = require("@fino/yaml")

print(yaml.encode({
    name = "demo",
    version = "1.10",
    ports = {8080, 8443},
    owner = yaml.null,
    script = "make\nmake test\n",
}))

-- Change one value and write the document again.
type Service = {image: string, replicas: number}
local services = (yaml.decode("- image: web:1.4\n  replicas: 2\n") :: any) :: {Service}
services[1].replicas = 3
print(yaml.encode(services))

local ok, message = pcall(yaml.encode, {jobs = {{run = print}}})
print(ok, message)
```

Output:

```text
name: demo
owner: null
ports:
  - 8080
  - 8443
script: |
  make
  make test
version: "1.10"

- image: web:1.4
  replicas: 3

false	yaml.encode: $["jobs"][1]["run"]: cannot encode function
```

## yaml.array

```luau
yaml.array<T>(values: {T}?): {T}
```

Returns a copy of `values` that always encodes as a list. Pass an empty table, or no argument, to get an empty list. You can add items to the result with `table.insert`. A list that has items does not need this function.

Raises an error when `values` has string keys or gaps, or is not a table.

Example:

```luau
--!strict
local yaml = require("@fino/yaml")

local tags = yaml.array({} :: {string})
print(yaml.encode({tags = tags, labels = {}}))
table.insert(tags, "new")
print(yaml.encode({tags = tags}))
```

Output:

```text
labels: {}
tags: []

tags:
  - new

```

## yaml.null

```luau
yaml.null: Null
```

Stands for YAML null. `yaml.decode` returns it for every null and for a key without a value, and `yaml.encode` writes it as `null`. It is not `nil`: it counts as true in a condition, so compare with `== yaml.null`. A key that is not in the document reads as `nil`.

It is a read-only table with `kind = "null"`, and it is not equal to `json.null`. `json.encode` and `toml.encode` write it as a table, so replace it before you pass decoded data to them.

Example:

```luau
--!strict
local yaml = require("@fino/yaml")

local user = (yaml.decode("name: Ada\nemail:\nphone: ~") :: any) :: {[string]: unknown}
print(user.email == yaml.null, user.phone == yaml.null)
print(user.email == nil, user.address == nil)
```

Output:

```text
true	true
false	true
```

## Types

### type Value

```luau
type Value = boolean | number | string | Null | {Value} | Mapping
```

Any value that `yaml.decode` can return.

Type name in a script: `yaml.Value`.

### type Null

The type of `yaml.null`.

Type name in a script: `yaml.Null`.

- `read kind: "null"`: always `"null"`.

### type Mapping

```luau
type Mapping = {[string]: Value?}
```

A decoded map. Keys are always strings, and a key that is not in the document reads as `nil`.

Type name in a script: `yaml.Mapping`.
