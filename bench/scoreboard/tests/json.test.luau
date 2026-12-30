--!strict
-- The JSON group's own rules, and the JSON the harness reads and writes.
local json = require("../lib/ordered-json")
local json_group = require("../lib/groups/json")
local support = require("./support")
local test = require("@fino/test")

local shorten = json_group.shorten_integers

return {
    ["only integers no double holds are cut"] = function()
        local document = '{"id": 505874924095815681, "id_str": "505874924095815681", "safe": 9007199254740991,'
            .. ' "next": 9007199254740992, "negative": -505874924095815681, "real": 505874924095815681.5,'
            .. ' "power": 5e30, "list": [1,12345678901234567890,3], "quoted \\" 99999999999999999999": 1}'
        local cut, count = shorten(document)
        test.equal(count, 4)
        -- Everything that is not one of the four literals is the same bytes.
        test.equal(cut, '{"id": 505874924095815, "id_str": "505874924095815681", "safe": 9007199254740991,'
            .. ' "next": 900719925474099, "negative": -505874924095815, "real": 505874924095815681.5,'
            .. ' "power": 5e30, "list": [1,123456789012345,3], "quoted \\" 99999999999999999999": 1}')
    end,

    ["a document without large integers is unchanged"] = function()
        local document = '{"a": [1.5, -2, 9007199254740991, "18446744073709551616"], "b": null}'
        local same, count = shorten(document)
        test.equal(same, document)
        test.equal(count, 0)
        -- Cutting twice changes nothing more: 15 digits are always safe.
        local once = shorten("[18446744073709551616]")
        test.equal(once, "[184467440737095]")
        test.equal((shorten(once)), once)
    end,

    ["two documents are equal when their values are"] = function()
        local function equal(left: string, right: string): boolean
            local decode = require("@fino/json").decode
            return json_group.json_equal(decode(left), decode(right))
        end
        test.equal(equal('{"a": [1, 2.5], "b": null}', '{"b": null, "a": [1, 2.5]}'), true)
        -- What a Lua table cannot express: a null member, and which kind of empty a value is.
        test.equal(equal('{"a": null}', "{}"), true)
        test.equal(equal("{}", '{"a": null}'), false)
        test.equal(equal("[]", "{}"), true)
        test.equal(equal("[1.0000000000000001]", "[1]"), true)
        test.equal(equal("[1, 2]", "[2, 1]"), false)
        test.equal(equal("[1, 2]", "[1, 2, 3]"), false)
        test.equal(equal('["1"]', "[1]"), false)
        test.equal(equal("[true]", "[1]"), false)
    end,

    ["a decoded document is written back as it was"] = function()
        local document = '{\n "z": [\n  1,\n  "\\u00e9 \\"q\\" \\\\ \\n",\n  true\n ],\n "a": null,\n "m": {\n  "b": 0.5,\n'
            .. '  "a": []\n },\n "e": {}\n}'
        test.equal(json.encode(json.decode(document), 1), document)
        test.equal(json.decode(document).a, nil) -- a null member reads as absent
        test.equal(table.concat(json.keys(json.decode(document)), " "), "z m e")
    end,

    ["a malformed document is refused"] = function()
        for _, document in {"", "{", "[1,]", '{"a" 1}', '"\\x"', "[1] 2", "nul", "01", '"\n"', "{1: 2}"} do
            assert(not pcall(json.decode, document), document)
        end
    end,

    ["the order of members can be set, with nulls for absent ones"] = function()
        test.equal(json.encode(json.ordered({b = 1, a = 2, c = 3}, {"a", "missing", "none?", "b"}), 1),
            '{\n "a": 2,\n "none": null,\n "b": 1,\n "c": 3\n}')
        support.contains(json.encode({list = json.array({}), object = {}}, 1), '"list": []')
        support.contains(json.encode({list = json.array({}), object = {}}, 1), '"object": {}')
    end,
}
