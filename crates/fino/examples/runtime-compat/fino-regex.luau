--!strict
-- fino: script
local regex = require("@fino/regex")
local workload = require("./regex-workload")
local result = workload(regex.find)

for _, case in {
    {pattern = [[^\w{3,20}$]], text = "ada"},
    {pattern = [[^\w{3,32}$]], text = "åda"},
    {pattern = [[^[\w.+-]{1,64}@example\.com$]], text = "åda+notes@example.com"},
    {pattern = [[^[A-Za-z0-9_]{3,32}$]], text = "ada_32"},
    {pattern = [[^\p{L}{3}$]], text = "åβ猫"},
    {pattern = [[^\d{3,}$]], text = "1234"},
} do
    assert(assert(regex.find(case.pattern, case.text)).text == case.text)
end
assert(regex.find([[^\w{3,32}$]], "ab") == nil)
assert(assert(regex.find([[^\w{3,32}$]], string.rep("a", 32))).finish == 32)
assert(regex.find([[^\w{3,32}$]], string.rep("a", 33)) == nil)

-- Groups by number and by name. The second one takes no part in a match without a port.
local ADDRESS = [[(?<host>[a-zà-ÿ.]+)(?::(?<port>[0-9]+))?]]
local plain = assert(regex.find(ADDRESS, "café.example"))
assert(plain.groups.host == "café.example" and plain.groups[1] == plain.groups.host)
assert(plain.groups.port == nil and plain.groups[2] == nil)

local found = {}
for _, match in regex.find_all(ADDRESS, "é.org:80, b.org") do
    table.insert(found, `{match.start}-{match.finish} {match.groups.host} {match.groups.port or "none"}`)
end
assert(table.concat(found, "; ") == "1-9 é.org 80; 12-16 b.org none")

assert(regex.replace_all(ADDRESS, "é.org:80, b.org", "<${host}|$2>") == "<é.org|80>, <b.org|>")
local counted = regex.replace_all("[0-9]+", "2 × 10", function(match)
    return tostring((tonumber(match.text) or 0) + 1)
end)
assert(counted == "3 × 11")
print(result)
return result
