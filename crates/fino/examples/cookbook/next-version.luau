--!strict
-- fino: script
-- Print the next semantic version, from the Conventional Commits since the last vX.Y.Z tag.
-- A breaking change raises the major version, feat the minor version and any other commit the patch.
-- Exits with 1 when there are no commits since that tag, and 2 when Git fails.
-- Usage: fino next-version.luau
-- Replaces: `git describe --tags --abbrev=0 | awk -F. '{print $1 "." $2 "." $3 + 1}'` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx = host.arguments(...)

local function git(...: string): string
    -- 16 MiB is the most that Fino captures. The default of 1 MiB is too small for a large repository.
    local result = process.run(ctx, {"git", ...}, {max_output = 16 * 1024 * 1024})
    if not result.success then
        process.exit(ctx, 2, `git {(...)} failed: {string.match(result.stderr or "", "[^\n]*")}`)
    end
    return result.stdout or ""
end

-- Version order puts v1.10.0 above v1.9.0. The pattern skips other tags and pre-releases.
local last: string? = nil
local major, minor, patch = 0, 0, 0
for _, tag in string.split(git("tag", "--merged", "HEAD", "--sort=-version:refname"), "\n") do
    local x, y, z = string.match(tag, "^v(%d+)%.(%d+)%.(%d+)$")
    if x and y and z then
        last = tag
        major, minor, patch = tonumber(x) or 0, tonumber(y) or 0, tonumber(z) or 0
        break
    end
end
if last == nil then
    io.write_line(ctx, "v0.1.0")
    return
end

local breaking, feature, count = false, false, 0
-- With -z a NUL ends each message, because a message can hold blank lines.
for _, message in string.split(git("log", "-z", "--no-show-signature", "--format=%B", `{last}..HEAD`, "--"), "\0") do
    if message ~= "" then
        count += 1
        local kind, middle = string.match(message, "^(%a+)([^:%s]*): ")
        breaking = breaking
            or string.match(middle or "", "!$") ~= nil
            or string.find(message, "\nBREAKING[ -]CHANGE: ") ~= nil
        feature = feature or kind == "feat"
    end
end

if count == 0 then
    process.exit(ctx, 1, `no commits since {last}`)
elseif breaking then
    major, minor, patch = major + 1, 0, 0
elseif feature then
    minor, patch = minor + 1, 0
else
    patch += 1
end
io.write_line(ctx, `v{major}.{minor}.{patch}`)
