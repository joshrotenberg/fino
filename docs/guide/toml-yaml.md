# TOML and YAML

Use TOML for configuration that people write and scripts read. Fino can also write new TOML and YAML files, but it cannot change one and keep its comments.

Every function, option and limit: [`toml`](../reference/toml.md) and [`yaml`](../reference/yaml.md) in the module reference.

## Read a configuration file

<!-- sample: file=app.toml -->

```toml
name = "demo"
port = 8080

[database]
path = "data.db"
```

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local toml = require("@fino/toml")
local ctx = host.arguments(...)

type Config = {name: string, port: number, database: {path: string}}

local config = (toml.decode(fs.read(ctx, "app.toml")) :: any) :: Config
print(config.name, config.port + 1, config.database.path)
```

<!-- sample: output -->

```text
demo	8081	data.db
```

`::` tells the checker the shape and does not test the data. The next section tests a value instead.

## Decode TOML

`require("@fino/toml").decode(text)` takes a UTF-8 TOML document up to 4 MiB, with at most 250,000 tables and arrays, and returns a `toml.Document` in the CLI or a caller-owned VM. TOML tables use string keys, arrays use dense 1-based indices, and arrays of tables follow the same rules. The exported `toml.Value` type covers tables, arrays, booleans, numbers and strings. A missing key reads as `nil`. Within each assignment, the decoder accepts up to 64 levels of keys and array elements, counting from the current table header. A header can contain up to 64 key components. [Typed module](../../crates/fino/stdlib/toml.luau)

```luau
--!strict
local toml = require("@fino/toml")
local config = toml.decode("port = 8080")
local port = config.port
assert(type(port) == "number")
print(port + 1)
```

<!-- sample: output -->

```text
8081
```

Local dates, local times, local date-times and offset date-times become strings with the exact spelling in the source, including fractional seconds and offsets. Integers must be within ±9,007,199,254,740,991. Floats use binary64 precision and accept TOML's explicit infinities and NaNs. A finite literal that overflows binary64 raises an error. Use `pcall` to catch decode errors. Syntax diagnostics include a 1-based line and column when the parser supplies a location. [CLI and embedding tests](../../crates/fino/tests/toml.rs) · [Pinned runtime comparison](../runtime-compatibility.md#toml-decoding)

## Write a configuration

`toml.encode(document)` accepts a root table with UTF-8 string keys and returns a TOML string. Annotate a configuration as `toml.Input` to check its field values during construction. Nested string-keyed tables become inline tables and dense, 1-based arrays retain their order. An empty table encodes as `{}`. Use `toml.array()` for an empty array or `toml.array(values)` for a shallow array copy. Decoded arrays keep their shape, including when emptied. An empty list that `@fino/json` or `@fino/yaml` decoded or made with `array` is written as `[]` too.

```luau
--!strict
local toml = require("@fino/toml")
local tags: {string} = {}
local config: toml.Input = {
    release = toml.datetime("2026-12-10"),
    label = "2026-12-10",
    tags = toml.array(tags),
}
print(toml.encode(config))
```

`toml.datetime(text)` validates a local date, time, date-time or offset date-time and retains its spelling in a read-only `.text` field. The encoder emits this value as a TOML literal. Ordinary strings always encode as strings. To retain a decoded field’s TOML date type when writing it again, pass its string through `toml.datetime`.

Integral Luau numbers within the safe integer range encode as TOML integers. Other numbers, including negative zero, infinities and NaN, encode as floats. The encoder accepts 64 levels from the root and writes at most 4 MiB. It does not count tables and arrays, so `toml.decode` can refuse a document with more than 250,000 of them that `toml.encode` wrote. Cycles, mixed keys, sparse arrays, invalid UTF-8 and unsupported value types raise errors. Repeated references to an acyclic table encode its contents at each occurrence. Key order is unspecified. [Strict encoding fixture](../../crates/fino/examples/runtime-compat/fino-toml-encode.luau)

## Change one value in a file

Do not decode a file that people edit, change it and encode it again. The new text has no comments and no `[table]` headers, the order of the keys can change, and dates become strings.

```luau
--!strict
local toml = require("@fino/toml")
print((toml.encode(toml.decode("# the live database\n[database]\npath = \"data.db\"\n"))))
```

<!-- sample: output -->

```text
database = {path = "data.db"}

```

Change the text of the one line instead, and decode the result to test it before you write it. A script in the [cookbook](../cookbook.md) does this for a number. From a checkout, try it on a small file.

<!-- sample: checkout -->

```sh
printf '# raised by each release\nbuild = 41\n\n[database]\npath = "data.db"\n' > app.toml
fino crates/fino/examples/cookbook/config-edit.luau app.toml
cat app.toml
```

<!-- sample: output -->

```text
app.toml: build 42
# raised by each release
build = 42

[database]
path = "data.db"
```

## Read YAML configuration

```luau
--!strict
local yaml = require("@fino/yaml")

local text = [[
name: demo
ports:
  - 8080
  - 8081
owner: null
]]
local config = yaml.decode(text) :: any
print(config.name, config.ports[2], config.owner == yaml.null, config.missing)
```

<!-- sample: output -->

```text
demo	8081	true	nil
```

`require("@fino/yaml").decode(text)` reads one UTF-8 document up to 16 MiB and returns a `yaml.Value`. The root can be a mapping, sequence or scalar. A mapping uses the decoded text of each scalar key, including numeric-looking keys. Sequences use dense 1-based indices. The frozen singleton `yaml.null` represents explicit nulls and empty nodes, including sequence elements. Compare it by identity. A missing key reads as `nil`. [Typed module](../../crates/fino/stdlib/yaml.luau) · [Strict fixture](../../crates/fino/examples/runtime-compat/fino-yaml.luau)

Plain values accept `true`, `false`, `null` and their title-case and uppercase forms, plus `~` for null. Signed decimal integers and unsigned `0x` hexadecimal and `0o` octal integers must be within ±9,007,199,254,740,991. Decimal fractions and exponent notation use finite Luau numbers. Source text uses YAML’s printable character set, including inside quotes. Double-quoted escapes can express control characters. Quoted and block scalars produce strings. Other plain text, including dates and `on`, stays text.

The decoder accepts up to 64 nested collections. A document can have up to 3,000,000 lists, maps and map keys together. A list or map in brackets can have about a million numbers or strings, and fewer items in a map or in a list of lists or maps, unless it starts on the same line as its `key:` in block style. Read a large JSON document with `json.decode`. The decoder rejects duplicate keys, complex keys, anchors, aliases, explicit node tags and additional documents. A syntax or representation error includes a one-based line and character column. Empty or comment-only input requires an explicit document marker or a value. Empty sequences and mappings are both ordinary empty Luau tables, and `json.encode`, `toml.encode` and `yaml.encode` still write each as what it was. [Runtime comparison](../runtime-compatibility.md#yaml-decoding)

## Write YAML

`yaml.encode(value)` returns YAML text for the same values that `decode` returns.

```luau
--!strict
local yaml = require("@fino/yaml")

local text = yaml.encode({
    name = "test",
    env = {RELEASED = "2026-12-30", DEBUG = "no"},
    steps = {{run = "cargo fmt --check\ncargo test\n"}},
    needs = yaml.array(),
})
print(text)
```

<!-- sample: output -->

```text
env:
  DEBUG: "no"
  RELEASED: "2026-12-30"
name: test
needs: []
steps:
  - run: |
      cargo fmt --check
      cargo test

```

Keys are sorted, so the same value always gives the same text. Text that another parser could read as a boolean, a null, a number or a date is quoted. That includes words such as `yes`, `no` and `on`, which YAML 1.1 reads as booleans. An empty table is written as `{}`. Use `yaml.array()` for an empty list. An empty list that `@fino/json` or `@fino/toml` decoded or made with `array` is written as `[]` too.

Do not use it to change one value in a file that people edit: comments, blank lines and the order of the keys are lost. A value that YAML cannot hold raises an error that names its place, as in `yaml.encode: $["steps"][1]: cannot encode function`. [Strict encoding fixture](../../crates/fino/examples/runtime-compat/fino-yaml-encode.luau) · [Tests](../../crates/fino/tests/yaml_encode.rs)
