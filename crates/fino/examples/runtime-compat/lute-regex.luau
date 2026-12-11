--!strict
local missing: {[string]: string} = {
    ["@std/regex"] = 'could not resolve child component "regex"',
    ["@lute/regex"] = 'could not resolve child component "regex"',
    ["@lune/regex"] = '@lune is not a valid alias',
}
for name, reason in missing do
    local loaded, err = pcall(require, name)
    assert(not loaded and tostring(err) == 'error requiring module "' .. name .. '": ' .. reason, tostring(err))
end
print("Regex module unavailable")
