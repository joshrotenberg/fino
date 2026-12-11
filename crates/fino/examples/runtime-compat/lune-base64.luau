local serde = require("@lune/serde")
for _, codec in {serde.decode, serde.encode} do
    local ok, err = pcall(codec, "base64", "Zm9v")
    assert(not ok and string.find(tostring(err), "Invalid format 'base64'", 1, true))
end
local ok, err = pcall(require, "@lune/base64")
assert(not ok and string.find(tostring(err), 'error requiring module "@lune/base64"', 1, true))
print("Base64 module and serde format unavailable")
