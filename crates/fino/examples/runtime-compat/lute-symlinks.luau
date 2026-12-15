--!strict
local fs = require("@std/fs")
local rawFs = require("@lute/fs")
local process = require("@std/process")
local workload = require("./symlink-workload")

local root = assert(process.args[2], "expected fixture directory")
for _, name in {"readlink", "readLink", "read_link"} do
    assert((fs :: any)[name] == nil and (rawFs :: any)[name] == nil)
end
local results = workload(root, function(target, link)
    fs.symbolicLink(target, link)
end, process.args[3] == "probe-empty")
assert(fs.type(root .. "/links/relative") == "file")
assert(fs.type(root .. "/links/directory") == "dir")
assert(not pcall(fs.type, root .. "/links/dangling"))
local target = fs.metadata(root .. "/links/relative")
assert(target.type == "file" and target.size == 10)
assert(not pcall(fs.metadata, root .. "/links/dangling"))
print(results)
