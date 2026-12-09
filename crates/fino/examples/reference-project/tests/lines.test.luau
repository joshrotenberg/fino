--!strict
local test = require("@fino/test")
local host = require("@fino/host")
local lines = require("../src/lines")

return {
    ["counts the sample file"] = function(ctx: host.Context)
        test.equal(lines.count(ctx.fs.read("sample.txt")), 2)
    end,
    ["counts a final line without a newline"] = function()
        test.equal(lines.count("tea\ncoffee"), 2)
        test.equal(lines.count(""), 0)
    end,
}
