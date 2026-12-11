--!strict
-- fino: script
local host = require("@fino/host")
local values = require("./check-values.lua")
local _, argv = host.arguments(...)
local locale = argv[1] or "en"
local amount: number = values.amount
values.verify(locale, if argv[2] == "fail" then 20 else amount)
print(`{locale}:{amount}`)
