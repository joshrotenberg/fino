-- fino: lua54
local assertions = require("./rocks/luassert.init.lua")
local amount <const> = 42

local function verify(locale, value)
    if locale == "fr" then require("./rocks/luassert.languages.fr.lua") end
    assertions.are.equal(amount, value)
end

return {amount = amount, verify = verify}
