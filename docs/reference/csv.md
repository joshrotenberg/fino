<!-- Generated from crates/fino/reference/csv.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# csv

Read and write CSV as arrays of string rows.

```luau
local csv = require("@fino/csv")
```

A row is an array of strings, and a document is an array of rows. Nothing is converted: `42` is the string `"42"`, and an empty field is the empty string. The first row has no special meaning, so a script that reads a header does so itself. CSV has no null, no dates and no types. Convert a field with `tonumber` when you need a number.

The separator is always a comma. The whole document is held in memory, and there is no size limit of its own. Fields are byte strings, so text that is not UTF-8 is kept as it is.

- [`csv.encode`](#csvencode): Returns `rows` as CSV text.
- [`csv.decode`](#csvdecode): Parses CSV text and returns its rows.

## csv.encode

```luau
csv.encode(rows: {{string}}): string
```

Returns `rows` as CSV text. Every field is in double quotes, a quote inside a field is doubled, and every row ends with a carriage return and a line feed. Rows may have different lengths. An empty array of rows gives an empty string.

Fields must be strings. Use `tostring` for numbers.

Raises an error for a field that is not a string, a row without fields, and a row or document with gaps or string keys. The message gives the row and field, counted from 1.

Example:

```luau
--!strict
local csv = require("@fino/csv")

local people = {{name = "Ada", age = 36}, {name = "Lin, Mei", age = 41}}
local rows = {{"name", "age"}}
for _, person in people do
    table.insert(rows, {person.name, tostring(person.age)})
end
local text = csv.encode(rows)
print((string.gsub(text, "\r\n", "\n")))

local ok, message = pcall(csv.encode, {{"a"}, {}})
print(ok, string.split(tostring(message), "\n")[1])
```

Output:

```text
"name","age"
"Ada","36"
"Lin, Mei","41"

false	runtime error: csv.encode: row 2 has no fields
```

## csv.decode

```luau
csv.decode(text: string): {{string}}
```

Parses CSV text and returns its rows. Rows may have different lengths, and a missing field is `nil`. An empty document gives an empty array. A header row is returned like any other row.

A row ends with a line feed, a carriage return or both. Empty lines are skipped. Spaces around a field are kept, and a quote after a space is ordinary text: `a, "b, c"` has three fields and `a,"b, c"` has two. A field in double quotes can hold commas, line breaks and doubled quotes. A byte order mark at the start of the text is removed.

Malformed quoting does not raise an error. A quoted field that is never closed takes the rest of the document, and text after a closing quote is added to the field. Check the number of fields in each row when the input may be damaged.

Raises an error when `text` is not a string.

Example:

```luau
--!strict
local csv = require("@fino/csv")

local rows = csv.decode('item,price\n"Tea, green",4.50\n\nMug,\n')
local header = table.remove(rows, 1)
assert(header, "the file has no header")
for _, row in rows do
    print(row[1], tonumber(row[2]))
end
print(#csv.decode(""))

-- The closing quote is missing, so the second line becomes part of the field.
local damaged = csv.decode('1,"open\n2,closed\n')
print(#damaged, #damaged[1])
```

Output:

```text
Tea, green	4.5
Mug	nil
0
1	2
```

## Short type names

The signatures on this page write these types out in full.

- `csv.Row` = `{string}`
- `csv.Rows` = `{{string}}`
