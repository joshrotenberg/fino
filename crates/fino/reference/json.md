Encode Luau values as JSON text and decode JSON text to Luau values.

Encoding and decoding each work on whole documents up to 16 MiB. Nesting is limited to 127 levels. Two values need care because a Luau table cannot express them directly: use `json.null` for a JSON `null` and `json.array()` for an empty array.

## encode

Returns `value` as compact JSON text, without spaces or line breaks. A table with string keys becomes an object. A table with the keys `1` to `n` becomes an array. An empty table becomes `{}`. It becomes `[]` when it is marked as a list: `json.array`, `toml.array` and `yaml.array` mark what they return, and `json.decode`, `toml.decode` and `yaml.decode` mark each list that they read. A list keeps its mark when the script empties it. A copy made with `table.clone` loses the mark. A key with the value `nil` is absent from the table, so it is absent from the output.

The keys of every object, nested ones included, are sorted by the bytes of their UTF-8 text, which is the order of `table.sort`: `"B"` comes before `"a"`, and `"item10"` before `"item2"`. Equal values always give the same text. No option turns the order off. To write another order, build the object's text from the encoded parts.

A whole number beyond plus or minus 9007199254740991 is written with a fraction or an exponent, such as `9007199254740992.0` or `1e+22`.

Raises an error for `nil`, a function, thread, buffer or userdata value, a table that mixes string and number keys or has gaps, a table that contains itself, text that is not UTF-8, and `nan` or an infinite number.

```luau
--!strict
local json = require("@fino/json")

print(json.encode({ports = {8080, 8443}, host = "db"}))
print(json.encode({"text", 1.5, true, json.null}))
print(json.encode({}), json.encode(json.array()))

local ok, message = pcall(json.encode, {1, 2, name = "mixed"})
print(ok, message)
```

```text
{"host":"db","ports":[8080,8443]}
["text",1.5,true,null]
{}	[]
false	json.encode: expected a dense array without extra fields
```

## decode

Parses one JSON document and returns its value. Objects become tables with string keys, arrays become tables with number keys, and `null` becomes `json.null`. An array stays an array when `json.encode`, `toml.encode` or `yaml.encode` writes it, even when it is empty.

The result has the type `unknown`. In strict mode, check the type or cast the result before you use it, as the example does.

Raises an error for text that is not valid JSON, with the line and column of the problem. It also raises for text that is not UTF-8 and for integers beyond plus or minus 9007199254740991, which could lose digits. A number with a fraction or an exponent, such as `1e22`, has no such limit.

```luau
--!strict
local json = require("@fino/json")

type Release = {name: string, tags: {string}}
local release = json.decode('{"name": "fino", "tags": ["luau", "rust"]}') :: Release
print(release.name, #release.tags)

local ok, message = pcall(json.decode, '{"name": }')
print(ok, message)
```

```text
fino	2
false	json.decode: expected value at line 1 column 10
```

## array

Returns a copy of `values` that always encodes as a JSON array. Pass an empty table, or no argument, to get an empty array. You can add items to the result with `table.insert`. In strict mode, give an empty table its item type as the example does, because `json.array()` alone has items of type `unknown`.

Raises an error when `values` has string keys or gaps.

```luau
--!strict
local json = require("@fino/json")

local tags = json.array({} :: {string})
print(json.encode({tags = tags}))
table.insert(tags, "new")
print(json.encode({tags = tags}))
```

```text
{"tags":[]}
{"tags":["new"]}
```

## is_array

Returns `true` when `json.encode` would write `value` as an array, and `false` for any other value. Use it on decoded data to tell an empty array from an empty object.

```luau
--!strict
local json = require("@fino/json")

print(json.is_array(json.decode("[]")), json.is_array(json.decode("{}")))
print(json.is_array({1, 2}), json.is_array("text"))
```

```text
true	false
true	false
```

## null

Stands for JSON `null`. `json.decode` returns it for every `null`, and `json.encode` writes it as `null`. It is not `nil`: it counts as true in a condition, so compare with `== json.null`.

```luau
--!strict
local json = require("@fino/json")

local user = json.decode('{"name": "Ada", "email": null}') :: {[string]: unknown}
print(user.email == json.null, user.email == nil, user.phone == nil)
print(json.encode({email = json.null}))
```

```text
true	false	true
{"email":null}
```
