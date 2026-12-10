local fs = require("@lune/fs")
local root = require("@lune/process").args[1]

for _, name in {"symlink", "symbolicLink", "readlink", "readLink", "read_link"} do
    assert(fs[name] == nil)
end
local existing = fs.metadata(root .. "/seed-file-link")
local dangling = fs.metadata(root .. "/seed-dangling")
assert(existing.exists and existing.kind == "file")
assert(not dangling.exists and dangling.kind == nil)
print("symlink creation and target text unavailable")
