--!strict
local missing: {[string]: string} = {
    ["@std/toml"] = 'could not resolve child component "toml"',
    ["@lute/toml"] = 'could not resolve child component "toml"',
    ["@lune/serde"] = '@lune is not a valid alias',
}
for name, reason in missing do
    local loaded, err = pcall(require, name)
    assert(not loaded and tostring(err) == 'error requiring module "' .. name .. '": ' .. reason, tostring(err))
end
print("TOML module unavailable")
