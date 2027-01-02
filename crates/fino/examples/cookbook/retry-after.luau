--!strict
-- fino: script
-- Fetch a URL, and after a 429 or 503 wait as long as the server asks before the next try.
-- Each request has TIMEOUT_SECONDS to finish, 60 without it. A request that runs out of time is not repeated.
-- Exits with 1 when it gives up or the request fails, and 2 for wrong usage, such as a malformed URL.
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
                if seconds > MAX_WAIT then process.exit(ctx, 1, `{url} asks to wait {seconds} s, more than {MAX_WAIT}`) end
                return seconds
            end
            local day, name, year, clock = string.match(header.value, "^%a+, (%d+) (%a%a%a) (%d+) (%d+:%d+:%d+) GMT$")
            local month = string.find("JanFebMarAprMayJunJulAugSepOctNovDec", name or "none", 1, true)
            if month == nil then process.exit(ctx, 1, `cannot read the header retry-after: {header.value}`) end
            local at = time.parse_rfc3339(`{year}-{string.format("%02d", (month :: number) // 3 + 1)}-{day}T{clock}Z`)
            local wait = math.max(0, math.ceil((at - time.now()) / 1000))
            if wait > MAX_WAIT then process.exit(ctx, 1, `{url} asks to wait until {time.format_rfc3339(at)}`) end
            return wait
        end
    end
    return 1
end

local seconds, status = 0, 0
for attempt = 1, attempts do
    local answered, problem = pcall(task.with_timeout, ctx, seconds + timeout, function(): string
        task.scope(ctx, function(scope)
            scope.wait(seconds)
            local response = http.request(ctx, scope, url)
            status = response.status
            if status == 429 or status == 503 then
                seconds = delay(response.headers)
                return
            end
            if status < 200 or status > 299 then process.exit(ctx, 1, `GET {url} returned {status}`) end
            for chunk in response.read do
                io.write(ctx, chunk)
            end
        end)
        return ""
    end)
    if not answered then
        if string.find(tostring(problem), "stdout: ", 1, true) then error(problem, 0) end -- a closed pipe
        local invalid = string.find(tostring(problem), "http: invalid:", 1, true)
        process.exit(ctx, if invalid then 2 else 1, `GET {url}: {string.match(tostring(problem), "[^\n]+")}`)
    end
    if status ~= 429 and status ~= 503 then
        break
    end
    if attempt >= attempts then process.exit(ctx, 1, `GET {url} returned {status} on attempt {attempt}`) end
    io.write_error_line(ctx, `attempt {attempt} returned {status}, next in {seconds} s`)
end
