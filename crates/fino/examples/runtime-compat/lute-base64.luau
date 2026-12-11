--!strict
local missing: {[string]: string} = {
    ["@std/base64"] = 'could not resolve child component "base64"',
    ["@lute/base64"] = 'could not resolve child component "base64"',
    ["@batteries/base64"] = '@batteries is not a valid alias',
}
for name, reason in missing do
    local ok, err = pcall(require, name)
    assert(not ok and tostring(err) == 'error requiring module "' .. name .. '": ' .. reason, tostring(err))
end
print("Base64 imports unavailable to disk script")
