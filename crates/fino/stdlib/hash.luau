--!strict
local check = require("@fino/context-check").check
local core = require("@fino/hash-core")

export type Hasher = {
    read update: (bytes: string) -> (),
    read finish: () -> string,
}
export type FileContext = {read fs: {read sha256_file: (path: string) -> string}}

local function sha256File(ctx: FileContext, path: string): string
    check(ctx, "fs", "hash.sha256_file")
    local digest = ctx.fs.sha256_file
    if type(digest) ~= "function" then
        error("hash.sha256_file: host does not provide fs.sha256_file", 2)
    end
    return digest(path)
end

local sha256Hasher: () -> Hasher = core.sha256_hasher

return table.freeze({sha256 = core.sha256, sha256_file = sha256File, sha256_hasher = sha256Hasher})
