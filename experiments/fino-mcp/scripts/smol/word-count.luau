#!/usr/bin/env fino
--!strict
local smol = require("@fino/smol")
local json = require("@fino/json")
local ctx, argv: {string} = ...

local report = smol.with_machine(ctx, {target = "local", image = "alpine:3.22", network = false}, function(vm: smol.Machine)
    ctx.io["write-error-line"](vm.name)
    vm.copy_in(argv[1], "/opt/fino")
    vm.copy_in(argv[2], "/tmp/notes.txt")

    local route = vm.exec({"ip", "route", "show", "default"})
    assert(route.exit_code == 0 and route.stdout == "", "unexpected guest default route")
    local digest = vm.exec({"sha256sum", "/opt/fino/word-count.tool.luau"})
    assert(digest.exit_code == 0, digest.stderr)

    local result = vm.exec({
        "env", "PATH=/opt/fino/bin:/usr/local/bin:/usr/bin:/bin",
        "fino", "/opt/fino/word-count.tool.luau", "/tmp", "notes.txt",
    })
    return {result = result, default_route = route.stdout, tool_digest = digest.stdout}
end)
return json.encode(report)
