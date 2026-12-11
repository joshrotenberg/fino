--!strict
local missing: {[string]: string} = {
    ["@std/yaml"] = 'could not resolve child component "yaml"',
    ["@lute/yaml"] = 'could not resolve child component "yaml"',
    ["@lune/serde"] = '@lune is not a valid alias',
}
for name, reason in missing do
    local loaded, err = pcall(require, name)
    assert(not loaded and tostring(err) == 'error requiring module "' .. name .. '": ' .. reason, tostring(err))
end
print("YAML module unavailable")
