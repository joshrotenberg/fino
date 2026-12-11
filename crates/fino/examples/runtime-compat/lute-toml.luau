--!strict
for _, name in {"@std/toml", "@lute/toml", "@lune/serde"} do
    local loaded, err = pcall(require, name)
    assert(not loaded and string.find(tostring(err), name, 1, true), name)
end
print("TOML module unavailable")
