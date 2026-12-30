--!strict
-- fino: script
-- Fetch a URL, and after a 429 or 503 wait as long as the server asks before the next try.
-- Usage: fino retry-after.luau URL [ATTEMPTS]
-- Replaces: `curl -fsS --retry 5 URL` (shell)
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local usage = "usage: retry-after.luau URL [ATTEMPTS]"
local url = assert(argv[1], usage)
local attempts = tonumber(argv[2] or "5") or error(usage, 0)
assert(attempts >= 1 and attempts % 1 == 0, usage)
local MAX_WAIT = 300
local MONTHS = {Jan = 1, Feb = 2, Mar = 3, Apr = 4, May = 5, Jun = 6,
    Jul = 7, Aug = 8, Sep = 9, Oct = 10, Nov = 11, Dec = 12}

-- The header holds seconds, or a date such as "Wed, 21 Oct 2026 07:28:00 GMT".
local function delay(headers: {http.Header}): number
    for _, header in headers do
        if header.name == "retry-after" then
            local seconds = string.match(header.value, "^%d+$")
            if seconds ~= nil then
                return tonumber(seconds) :: number
            end
            local d, m, y, H, M, S = string.match(header.value, "^%a+, (%d+) (%a+) (%d+) (%d+):(%d+):(%d+) GMT$")
            local month = MONTHS[m or ""]
            assert(month ~= nil, `cannot read the header retry-after: {header.value}`)
            local at = os.time({year = tonumber(y) :: number, month = month, day = tonumber(d) :: number,
                hour = tonumber(H) :: number, min = tonumber(M) :: number, sec = tonumber(S) :: number})
            return math.max(0, at - os.time())
        end
    end
    return 1
end

task.scope(ctx, function(scope)
    for attempt = 1, attempts do
        local response = http.request(ctx, scope, url)
        if response.status == 200 then
            for chunk in response.read do
                io.write(ctx, chunk)
            end
            return
        end
        response.close()
        local busy = response.status == 429 or response.status == 503
        if not busy or attempt == attempts then
            error(`GET {url} returned {response.status} on attempt {attempt}`, 0)
        end
        local seconds = delay(response.headers)
        if seconds > MAX_WAIT then
            error(`{url} asks to wait {seconds} s, more than {MAX_WAIT}`, 0)
        end
        io.write_error_line(ctx, `attempt {attempt} returned {response.status}, next in {seconds} s`)
        scope.wait(seconds)
    end
end)
