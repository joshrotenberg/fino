--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local hash = require("@fino/hash")
local ctx, args = host.arguments(...)
local limit = 16 * 1024 * 1024
local exact = fs.read_bounded(ctx, args[1], limit)
assert(#exact == limit and hash.sha256(exact) == args[5])
assert(fs.read_bounded(ctx, args[4], 0) == "")
local function expectTooLarge(path: string, maxBytes: number)
    local ok, err = pcall(fs.read_bounded, ctx, path, maxBytes)
    assert(not ok and string.find(tostring(err), "input exceeds " .. tostring(maxBytes) .. " bytes", 1, true))
end
expectTooLarge(args[2], limit)
expectTooLarge(args[3], 7)
expectTooLarge(args[1], 0)
