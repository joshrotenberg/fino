--!strict
-- fino: script
-- Print the header and claims of a JSON Web Token and say when it expires.
-- The signature is not checked. The token comes from standard input, which
-- keeps it out of the shell history and the process list.
-- Exits with 1 when the input is not a valid token. An expired token is still valid input.
-- Usage: pbpaste | fino jwt-decode.luau
-- Replaces: `cut -d. -f2 | tr _- /+ | base64 -d 2>/dev/null | jq .` (shell)
local base64 = require("@fino/base64")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local time = require("@fino/time")
local ctx = host.arguments(...)

local line = io.read_line(ctx) or process.exit(ctx, 1, "no token on standard input")
local token = string.gsub(string.gsub(line, "^%s*[Aa]uthorization:", ""), "^%s*[Bb]earer%s", "")
local parts = string.split(string.gsub(token, "%s", ""), ".")
if #parts ~= 3 then
    process.exit(ctx, 1, `a signed token has 3 parts with dots between them, this has {#parts}`)
end

local function decode(name: string, part: string): string
    -- Tokens use the URL-safe alphabet without padding.
    local standard = string.gsub(string.gsub(part, "-", "+"), "_", "/")
    local ok, text = pcall(base64.decode, standard .. string.rep("=", -#standard % 4))
    return if ok then text else process.exit(ctx, 1, `the {name} is not valid: {string.match(tostring(text), "[^\n]+")}`)
end

-- Print the text as it was signed, and before it is read, so that no claim can hide it.
local header, payload = decode("header", parts[1]), decode("payload", parts[2])
io.write_line(ctx, header)
io.write_line(ctx, payload)

-- json.decode refuses whole numbers over 2^53. Only exp is needed here, so cut the others down.
local safe = string.gsub(payload, string.rep("%d", 16) .. "+", "9007199254740991")
local ok, claims = pcall(json.decode, safe)
if not ok or type(claims) ~= "table" or json.is_array(claims) then
    process.exit(ctx, 1, "the payload is not valid: it is not a JSON object")
end
local expires = (claims :: {[string]: unknown}).exp
if type(expires) == "number" and expires >= 253402300800 then
    io.write_line(ctx, "expires after the year 9999")
elseif type(expires) == "number" then
    local date = time.format_rfc3339(math.floor(expires) * 1000)
    io.write_line(ctx, if expires <= os.time() then `expired at {date}` else `expires at {date}`)
elseif expires == nil then
    io.write_line(ctx, "does not expire")
else
    process.exit(ctx, 1, "the exp claim is not a number")
end
