--!strict
local host = require("@fino/host")
local wrapperHost = require("./lua-wrapper-host/host")
local supportHost = require("wrapper_host")
local luv = require("luv")
local dkjson = require("dkjson")
local codexStdin = require("codex_wrapper.posix_stdin")
local claudeStdin = require("claude_wrapper.posix_stdin")
local fixture = require("./fixture-main")

local function main(ctx: host.Context, args: host.Args)
    assert(rawequal(supportHost, wrapperHost), "support must use the staged host")
    assert(rawequal(luv, wrapperHost.luv), "luv must use the staged host")
    assert(rawequal(dkjson, wrapperHost.dkjson), "dkjson must use the staged host")
    assert(rawequal(codexStdin, wrapperHost.stdin), "Codex stdin must use the staged host")
    assert(rawequal(claudeStdin, wrapperHost.stdin), "Claude stdin must use the staged host")
    print("file-backed wrapper host aliases share one instance")
    fixture.main(ctx, args)
end

return {main = main}
