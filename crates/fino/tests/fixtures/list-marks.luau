--!strict
-- fino: script
-- An empty list stays a list between @fino/json, @fino/toml and @fino/yaml.
local json = require("@fino/json")
local toml = require("@fino/toml")
local yaml = require("@fino/yaml")

type List = {unknown}
type Source = {name: string, field: () -> List, item: () -> List, filled: () -> List}
type Target = {name: string, encode: (unknown) -> string, field: string, item: string, map: string}

local function tags(document: unknown): List
    return (document :: {tags: List}).tags
end

local function decoded(name: string, decode: (string) -> unknown, field: string, item: string, filled: string): Source
    return {
        name = `{name}.decode`,
        field = function()
            return tags(decode(field))
        end,
        item = function()
            return tags(decode(item))[1] :: List
        end,
        filled = function()
            return tags(decode(filled))
        end,
    }
end

local function made(name: string, array: (List?) -> List): Source
    return {
        name = `{name}.array`,
        field = function()
            return array()
        end,
        item = function()
            return array({})
        end,
        filled = function()
            return array({1})
        end,
    }
end

local sources: {Source} = {
    decoded("json", json.decode, '{"tags":[]}', '{"tags":[[]]}', '{"tags":[1]}'),
    decoded("toml", toml.decode, "tags = []", "tags = [[]]", "tags = [1]"),
    decoded("yaml", yaml.decode, "tags: []", "tags: [[]]", "tags: [1]"),
    made("json", json.array),
    made("toml", toml.array),
    made("yaml", yaml.array),
}

local targets: {Target} = {
    {
        name = "json",
        encode = json.encode,
        field = '{"tags":[]}',
        item = '{"tags":[[]]}',
        map = '{"tags":{}}',
    },
    {
        name = "toml",
        encode = function(value)
            return toml.encode(value :: toml.Input)
        end,
        field = "tags = []\n",
        item = "tags = [[]]\n",
        map = "tags = {}\n",
    },
    {
        name = "yaml",
        encode = function(value)
            return yaml.encode(value :: any)
        end,
        field = "tags: []\n",
        item = "tags:\n  - []\n",
        map = "tags: {}\n",
    },
}

local function writes(target: Target, value: unknown, expected: string, what: string)
    local text = target.encode(value)
    if text ~= expected then
        error(string.format("%s to %s: expected %q, got %q", what, target.name, expected, text), 2)
    end
end

local maps: {unknown} = {
    tags(json.decode('{"tags":{}}')),
    tags(toml.decode("tags = {}")),
    tags(yaml.decode("tags: {}")),
    {},
}

for _, target in targets do
    for _, source in sources do
        local field = source.field()
        writes(target, {tags = field}, target.field, `{source.name} in a field`)
        writes(target, {tags = {source.item()}}, target.item, `{source.name} in a list`)
        assert(json.is_array(field), source.name)

        local emptied = source.filled()
        table.remove(emptied)
        writes(target, {tags = emptied}, target.field, `{source.name} emptied`)

        local copy = table.clone(field)
        writes(target, {tags = copy}, target.map, `a clone of {source.name}`)
        assert(not json.is_array(copy), source.name)
    end
    for _, map in maps do
        writes(target, {tags = map}, target.map, "an empty map")
        assert(not json.is_array(map))
    end
end

-- A TOML document is a table with string keys, so a list cannot be one.
assert(toml.encode({}) == "")
local lists: {[string]: any} = {
    ["json.decode"] = json.decode("[]"),
    ["yaml.decode"] = yaml.decode("[]"),
    ["json.array"] = json.array(),
    ["yaml.array"] = yaml.array(),
}
for name, list in lists do
    local ok, message = pcall(toml.encode, list)
    assert(not ok and string.find(tostring(message), "toml.encode expects a string-keyed document", 1, true) ~= nil, name)
end

local result = "empty lists and empty maps kept between json, toml and yaml"
print(result)
return result
