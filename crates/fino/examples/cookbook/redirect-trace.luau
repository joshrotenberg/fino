--!strict
-- fino: script
-- Show the status and address of each step in a redirect chain.
-- Exits with 1 when a request fails or the chain does not end, and 2 for wrong usage, such as a
-- malformed URL.
-- Usage: fino redirect-trace.luau URL
-- Replaces: `curl -sIL URL | grep -iE '^(HTTP|location)'` (shell)
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local first = argv[1] or process.exit(ctx, 2, "usage: redirect-trace.luau URL")
local MAX_HOPS = 10

-- A location can be a full URL, start at the host, or be relative to the page.
local function resolve(from: string, location: string): string
    local target = string.gsub(location, "#.*$", "")
    local scheme, authority, path = string.match(from, "^(%a+:)(//[^/?]+)([^?]*)")
    assert(scheme ~= nil and authority ~= nil and path ~= nil, "not an http URL: " .. from)
    if string.find(target, "^%a[%w+.-]*:") ~= nil then
        return target
    elseif string.sub(target, 1, 2) == "//" then
        return scheme .. target
    elseif string.sub(target, 1, 1) == "/" then
        return scheme .. authority .. target
    elseif target == "" or string.sub(target, 1, 1) == "?" then
        return scheme .. authority .. path .. target
    end
    return scheme .. authority .. (string.match(path, "^.*/") or "/") .. target
end

local url: string? = first
local done, problem = pcall(task.with_timeout, ctx, 30, function(): string
    task.scope(ctx, function(scope)
        local hops = 0
        while url ~= nil do
            local address = url :: string
            local response = http.request(ctx, scope, address)
            response.close()
            io.write_line(ctx, `{response.status} {url}`)
            local following: string? = nil
            for _, header in response.headers do
                if header.name == "location" and response.status >= 300 and response.status <= 399 then
                    following = resolve(address, header.value)
                end
            end
            url = following
            hops += 1
            if url ~= nil and hops > MAX_HOPS then
                process.exit(ctx, 1, `stopped after {MAX_HOPS} redirects`)
            end
        end
    end)
    return ""
end)
if not done then
    if string.find(tostring(problem), "stdout: ", 1, true) then error(problem, 0) end -- a closed pipe
    local invalid = string.find(tostring(problem), "http: invalid:", 1, true)
    process.exit(ctx, if invalid and url == first then 2 else 1, `GET {url}: {string.match(tostring(problem), "[^\n]+")}`)
end
