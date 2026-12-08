#!/usr/bin/env fino
--!strict
local smol = require("@fino/smol")
local json = require("@fino/json")
local ctx, argv: {string} = ...
assert(#argv == 3, "expected PACK SCRIPT INPUT")

local result = smol.with_machine(ctx, {pack = argv[1], target = "local", network = false}, function(vm: smol.Machine)
    ctx.io["write-error-line"](vm.name)
    local clean = vm.exec({"sh", "-ec", "test ! -e /tmp/word-count.tool.luau && test ! -e /tmp/notes.txt"})
    assert(clean.exit_code == 0, "expected a fresh workspace")
    local route = vm.exec({"ip", "route", "show", "default"})
    assert(route.exit_code == 0 and route.stdout == "", "unexpected guest default route")

    vm.copy_in(argv[2], "/tmp/word-count.tool.luau")
    vm.copy_in(argv[3], "/tmp/notes.txt")
    return vm.exec({"fino", "/tmp/word-count.tool.luau", "/tmp", "notes.txt"})
end)
return json.encode(result)
