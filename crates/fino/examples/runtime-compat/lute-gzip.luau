--!strict
local missing: {[string]: string} = {
    ["@std/gzip"] = 'could not resolve child component "gzip"',
    ["@lute/gzip"] = 'could not resolve child component "gzip"',
    ["@std/compression"] = 'could not resolve child component "compression"',
    ["@lute/compression"] = 'could not resolve child component "compression"',
    ["@lune/serde"] = '@lune is not a valid alias',
}
for name, reason in missing do
    local ok, err = pcall(require, name)
    assert(not ok and tostring(err) == 'error requiring module "' .. name .. '": ' .. reason, tostring(err))
end
print("gzip imports unavailable")
