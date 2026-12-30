<!-- Generated from crates/fino/reference/array.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# array

Map, filter, group and sort arrays without changing the input.

```luau
local array = require("@fino/array")
```

Every function takes the callback first and the array second, and returns a new table. The items are not copied, so a table in the result is the same table as in the input.

An array is a table with the keys `1` to `n` and no gaps. String keys are ignored. The result for an array with a `nil` in the middle is not specified.

- [`array.map`](#arraymap): Calls `f` on each item in order and returns an array of the results.
- [`array.filter`](#arrayfilter): Returns an array of the items for which `predicate` returns a true value, in their original order.
- [`array.group_by`](#arraygroup_by): Calls `keyFor` on each item and returns a table from each key to an array of the items with that key.
- [`array.sort`](#arraysort): Returns a sorted copy of `values`.

## array.map

```luau
array.map<T, U>(f: (T) -> U, values: {T}): {U}
```

Calls `f` on each item in order and returns an array of the results. The result has the same length as `values`, and an empty array gives an empty array. `f` receives only the item, not its position.

Raises when `values` is not a table and when `f` returns `nil`. To drop items, use `array.filter`. An error from `f` stops the call and reaches the caller.

Example:

```luau
--!strict
local array = require("@fino/array")

local prices = {250, 1200, 75}
local labels = array.map(function(cents: number): string
    return string.format("$%.2f", cents / 100)
end, prices)
print(table.concat(labels, " "))

local ok, message = pcall(function()
    return array.map(function(text: string): number?
        return tonumber(text)
    end, {"1", "two"})
end)
print(ok, string.find(tostring(message), "array.map callback returned nil", 1, true) ~= nil)
```

Output:

```text
$2.50 $12.00 $0.75
false	true
```

## array.filter

```luau
array.filter<T>(predicate: (T) -> unknown, values: {T}): {T}
```

Returns an array of the items for which `predicate` returns a true value, in their original order. Only `false` and `nil` count as false, so `0` and `""` keep the item. When no item matches, the result is an empty array. Raises when `values` is not a table.

Example:

```luau
--!strict
local array = require("@fino/array")

local files = {"main.luau", "notes.md", "util.luau"}
local scripts = array.filter(function(name: string): boolean
    return string.match(name, "%.luau$") ~= nil
end, files)
print(#scripts, table.concat(scripts, " "))
print(#files)
```

Output:

```text
2	main.luau util.luau
3
```

## array.group_by

```luau
array.group_by<T, K>(keyFor: (T) -> K, values: {T}): {[K]: {T}}
```

Calls `keyFor` on each item and returns a table from each key to an array of the items with that key. The items of a group keep their original order. An empty array gives an empty table.

The groups have no order. To print them in a fixed order, sort the keys first, as the example does. A key that no item has gives `nil`, not an empty array.

Raises when `values` is not a table and when `keyFor` returns `nil` or `nan`.

Example:

```luau
--!strict
local array = require("@fino/array")

type Task = {title: string, owner: string}
local tasks: {Task} = {
    {title = "write docs", owner = "Grace"},
    {title = "fix build", owner = "Ada"},
    {title = "review", owner = "Grace"},
}
local groups = array.group_by(function(item: Task): string
    return item.owner
end, tasks)

local owners: {string} = {}
for owner in groups do
    table.insert(owners, owner)
end
table.sort(owners)
for _, owner in owners do
    print(owner, #groups[owner], groups[owner][1].title)
end
print(groups["Linus"])
```

Output:

```text
Ada	1	fix build
Grace	2	write docs
nil
```

## array.sort

```luau
array.sort<T>(before: (T, T) -> boolean, values: {T}): {T}
```

Returns a sorted copy of `values`. `before(a, b)` returns `true` when `a` must come before `b`. Use `<` for ascending order and `>` for descending order.

The sort is not stable: two items that `before` treats as equal can end up in either order. Compare a second field when their order matters, as the example does.

Raises when `values` is not a table. `before` must return `false` for two equal items. With `<=` or another inconsistent rule, the call can raise `invalid order function for sorting` or give a wrong order. `before` cannot wait, for example with `scope.wait`. The callbacks of the other functions in this module can.

Example:

```luau
--!strict
local array = require("@fino/array")

type Player = {name: string, score: number}
local players: {Player} = {
    {name = "Linus", score = 7},
    {name = "Grace", score = 9},
    {name = "Ada", score = 7},
}
local ranking = array.sort(function(a: Player, b: Player): boolean
    if a.score ~= b.score then
        return a.score > b.score
    end
    return a.name < b.name
end, players)

for place, player in ranking do
    print(place, player.name, player.score)
end
print(players[1].name)
```

Output:

```text
1	Grace	9
2	Ada	7
3	Linus	7
Linus
```
