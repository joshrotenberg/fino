# CSV

`csv.decode` turns CSV text into rows, and `csv.encode` does the reverse. A row is an array of strings.

Every function, option and limit: [`csv`](../reference/csv.md) in the module reference.

## Read a file with a header

<!-- sample: file=prices.csv -->

```text
item,price
"Tea, green",4.50
Coffee,7
```

```luau
--!strict
-- fino: script
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

local rows = csv.decode(fs.read(ctx, "prices.csv"))
local header = table.remove(rows, 1) or error("the file is empty", 0)
local price = table.find(header, "price") or error("no price column", 0)

local total = 0
for number, row in rows do
    total += tonumber(row[price]) or error(`row {number + 1}: the price is not a number`, 0)
end
print(#rows, total)
```

<!-- sample: output -->

```text
2	11.5
```

The header was row 1 and is no longer in `rows`, so the message adds 1.

## Write a file

Every field must be a string. Use `tostring` for numbers.

```luau
--!strict
-- fino: script
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

local people = {{name = "Ada", age = 36}, {name = "Lin, Mei", age = 41}}
local rows = {{"name", "age"}}
for _, person in people do
    table.insert(rows, {person.name, tostring(person.age)})
end
fs.write(ctx, "people.csv", csv.encode(rows))
for _, line in fs.read_lines(ctx, "people.csv") do
    print(line)
end
```

<!-- sample: output -->

```text
"name","age"
"Ada","36"
"Lin, Mei","41"
```

## Rules of the format

`@fino/csv` exposes `encode(rows)` and `decode(text)` in Luau. Rows and fields use dense, 1-based arrays, and each field is a Luau byte string. Supply a header as the first row when you need one. Decoding returns it alongside the other rows. Convert numbers to strings when building a report. [Typed module](../../crates/fino/stdlib/csv.luau)

The writer quotes every field, doubles embedded quotes, and ends records with CRLF. An empty document encodes as an empty string. Each encoded row must contain at least one field, and rows can have different widths. The reader accepts LF and CRLF and skips blank lines outside quoted fields. [Codec tests](../../crates/fino/tests/csv.rs)

If a quoted field remains open at the end of input, the reader accepts the field through EOF. It keeps line breaks and commas inside the field, even when the next line looks like another record. For example, `csv.decode('a,"b\nc,d\n')` returns `{{"a", "b\nc,d\n"}}`. Closing the quote in `'a,"b"\nc,d\n'` yields two records. Validate input separately when your workflow must reject malformed CSV.

[A larger example writes a file summary as CSV](repository-examples.md#write-the-file-summary-as-csv)
