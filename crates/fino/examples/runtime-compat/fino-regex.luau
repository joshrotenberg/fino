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
print(result)
return result
