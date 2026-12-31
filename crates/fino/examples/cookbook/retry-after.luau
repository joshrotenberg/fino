--!strict
-- fino: script
-- Fetch a URL, and after a 429 or 503 wait as long as the server asks before the next try.
-- Each request has TIMEOUT_SECONDS to finish, 60 without it. A request that runs out of time is not repeated.
-- Usage: fino retry-after.luau URL [ATTEMPTS] [TIMEOUT_SECONDS]
-- Replaces: `curl -fsS --retry 5 URL` (shell)
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local time = require("@fino/time")
local ctx, argv = host.arguments(...)
local usage = "usage: retry-after.luau URL [ATTEMPTS] [TIMEOUT_SECONDS]"
local url = argv[1] or process.exit(ctx, 2, usage)
local attempts, timeout = tonumber(argv[2] or "5") or 0, tonumber(argv[3] or "60") or 0
if not (attempts >= 1 and attempts % 1 == 0 and timeout > 0 and timeout < 2 ^ 53) then process.exit(ctx, 2, usage) end
local MAX_WAIT = 300
-- The header holds seconds, or a date such as "Wed, 21 Oct 2026 07:28:00 GMT".
local function delay(headers: {http.Header}): number
    for _, header in headers do
        if header.name == "retry-after" then
            local seconds = tonumber(string.match(header.value, "^%d+$"))
            if seconds ~= nil then
                assert(seconds <= MAX_WAIT, `{url} asks to wait {seconds} s, more than {MAX_WAIT}`)
                return seconds
            end
            local day, name, year, clock = string.match(header.value, "^%a+, (%d+) (%a%a%a) (%d+) (%d+:%d+:%d+) GMT$")
            local month = string.find("JanFebMarAprMayJunJulAugSepOctNovDec", name or "none", 1, true)
            assert(month ~= nil, `cannot read the header retry-after: {header.value}`)
            local at = time.parse_rfc3339(`{year}-{string.format("%02d", month // 3 + 1)}-{day}T{clock}Z`)
            local wait = math.max(0, math.ceil((at - time.now()) / 1000))
            assert(wait <= MAX_WAIT, `{url} asks to wait until {time.format_rfc3339(at)}`)
            return wait
        end
    end
    return 1
end

local seconds, status = 0, 0
for attempt = 1, attempts do
    task.with_timeout(ctx, seconds + timeout, function()
        task.scope(ctx, function(scope)
            scope.wait(seconds)
            local response = http.request(ctx, scope, url)
            status = response.status
            if status == 429 or status == 503 then
                seconds = delay(response.headers)
                return
            end
            assert(status >= 200 and status <= 299, `GET {url} returned {status}`)
            for chunk in response.read do
                io.write(ctx, chunk)
            end
        end)
    end)
    if status ~= 429 and status ~= 503 then
        break
    end
    assert(attempt < attempts, `GET {url} returned {status} on attempt {attempt}`)
    io.write_error_line(ctx, `attempt {attempt} returned {status}, next in {seconds} s`)
end
