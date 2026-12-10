local fs = require("@lune/fs")

for _, name in {"link", "hardlink", "hardLink", "hard_link"} do
    assert(fs[name] == nil)
end
print("hard-link creation unavailable")
