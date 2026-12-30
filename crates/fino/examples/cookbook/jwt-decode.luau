--!strict
-- fino: script
-- Print the header and claims of a JSON Web Token and say when it expires.
-- The signature is not checked. The token comes from standard input, which
-- keeps it out of the shell history and the process list.
-- Usage: pbpaste | fino jwt-decode.luau
-- Replaces: `cut -d. -f2 | tr _- /+ | base64 -d 2>/dev/null | jq .` (shell)
local base64 = require("@fino/base64")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local time = require("@fino/time")
local ctx = host.arguments(...)

local line = io.read_line(ctx) or error("no token on standard input")
local token = string.gsub(string.gsub(line, "%s", ""), "^Bearer", "")
local parts = string.split(token, ".")
if #parts ~= 3 then
    error(`a signed token has 3 parts with dots between them, this has {#parts}`)
end

local function decode(name: string, part: string): string
    -- Tokens use the URL-safe alphabet without padding.
    local standard = string.gsub(string.gsub(part, "-", "+"), "_", "/")
    local ok, text = pcall(function()
        local decoded = base64.decode(standard .. string.rep("=", -#standard % 4))
        assert(type(json.decode(decoded)) == "table", "not a JSON object")
        return decoded
    end)
    return if ok then text else error(`the {name} is not valid: {text}`)
end

-- Print the text as it was signed, not a copy that is encoded again.
local claims = decode("payload", parts[2])
io.write_line(ctx, decode("header", parts[1]))
io.write_line(ctx, claims)

local expires = (json.decode(claims) :: {[string]: unknown}).exp
if type(expires) == "number" then
    local date = time.format_rfc3339(math.floor(expires) * 1000)
    io.write_line(ctx, if expires <= os.time() then `expired at {date}` else `expires at {date}`)
elseif expires == nil then
    io.write_line(ctx, "does not expire")
else
    error("the exp claim is not a number")
end
