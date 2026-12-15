--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local workload = require("./symlink-workload")

local ctx, args = host.arguments(...)
local root = assert(args[1], "expected fixture directory")
local results = workload(root, function(target, link, targetKind)
    fs.symlink(ctx, target, link, targetKind)
end, true)

local targets: {[string]: string} = {
    absolute = root .. "/file",
    relative = ".././file",
    directory = "../directory",
    dangling = "../missing",
}
for name, target in targets do
    local path = root .. "/links/" .. name
    assert(fs.read_link(ctx, path) == target, path)
    local info = assert(fs.metadata(ctx, path), path)
    assert(info.kind == "symlink" and info.size == nil, path)
end
assert(not pcall(fs.read_link, ctx, root .. "/file"))
assert(not pcall(fs.read_link, ctx, root .. "/missing"))
assert(not pcall(fs.read_link, ctx, root .. "/links/directory/"))
print(results)
return results
