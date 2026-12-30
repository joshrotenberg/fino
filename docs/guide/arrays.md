# Arrays

`@fino/array` filters, maps, groups and sorts arrays. It needs no `ctx`, because it only works on values in memory.

Every function, option and limit: [`array`](../reference/array.md) in the module reference.

## Transform dense arrays

`@fino/array` provides `array.map(f, values)` and `array.filter(pred, values)` for dense, 1-based Luau arrays. Both visit elements in order and return fresh outer tables. A filtered row is the original Luau table. Mapping can return the same row or a different value. Each map call uses the callback's first result and raises an error if that result is `nil`. Filtering retains an element when the predicate's first result is truthy. [Array implementation](../../crates/fino/stdlib/array.luau)

```luau
local array = require("@fino/array")
local evens = array.filter(function(n: number) return n % 2 == 0 end, {1, 2, 3, 4})
local result = array.map(function(n: number) return n * 10 end, evens)
print(table.concat(result, ", "))
```

<!-- sample: output -->

```text
20, 40
```

The checker infers the callback's element type and the result's element type. [Checker and Rust embedding tests](../../crates/fino/tests/array.rs)

## Group and sort rows

`array.group_by(keyFor, values)` returns a new table of dense arrays. Each group keeps its rows in input order. The key function's first result must be a valid Luau table key. `array.sort(before, values)` returns a shallow sorted copy. The comparator returns true when its first argument belongs before its second. Equal elements have unspecified order, as in Luau's `table.sort`. Both helpers retain the original row values.

```luau
local array = require("@fino/array")
type Row = {kind: string, price: number}
local rows = {{kind = "tea", price = 7}, {kind = "coffee", price = 4}, {kind = "tea", price = 2}}
local grouped = array.group_by(function(row: Row) return row.kind end, rows)
local sorted = array.sort(function(a: Row, b: Row) return a.price < b.price end, grouped.tea)
print(sorted[1].price)
```

<!-- sample: output -->

```text
2
```

The checker infers the key and row types for grouping. Sorting uses an explicit Luau generic to connect the comparator's argument types with the array's element type. [Grouping source](../../crates/fino/stdlib/array.luau) · [Sorting source](../../crates/fino/stdlib/array-sort.luau)

## Sort text

`<` on strings, `table.sort` and `array.sort` with `<` compare bytes, not the alphabet of a language. Capital letters come before small ones, `é` comes after `z`, and `"10"` comes before `"9"`. `table.sort` changes the array itself, and `array.sort` returns a copy.

```luau
--!strict
local array = require("@fino/array")

local words = {"fig", "Pear", "éclair", "apple"}
table.sort(words)
print(table.concat(words, " "))

local any_case = array.sort(function(a: string, b: string): boolean
    return string.lower(a) < string.lower(b)
end, words)
print(table.concat(any_case, " "))

local sizes = {"10", "9", "100"}
table.sort(sizes)
print(table.concat(sizes, " "))
table.sort(sizes, function(a, b)
    return assert(tonumber(a)) < assert(tonumber(b))
end)
print(table.concat(sizes, " "))
```

<!-- sample: output -->

```text
Pear apple fig éclair
apple fig Pear éclair
10 100 9
9 10 100
```

`string.lower` changes only the letters A to Z, so `É` and `é` stay different. Fino has no function that sorts by the rules of a language. The cookbook script [semver-compare](../../crates/fino/examples/cookbook/semver-compare.luau) sorts version numbers.
