local fs = require("@lune/fs")
local root = require("@lune/process").args[1]

for _, name in {"symlink", "symbolicLink", "readlink", "readLink", "read_link"} do
    assert(fs[name] == nil)
end
local existing = fs.metadata(root .. "/seed-file-link")
local dangling = fs.metadata(root .. "/seed-dangling")
assert(existing.exists == true and existing.kind == "file" and existing.size == 10)
assert(dangling.exists == false and dangling.kind == nil and dangling.size == nil)
print("symlink creation and target text unavailable")
