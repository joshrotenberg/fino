--!strict
-- fino: script
-- Download a file and keep it only when its SHA-256 matches.
-- Follows up to 5 redirects, also to another host. Files can have up to 16 MiB.
-- Usage: fino download.luau URL FILE SHA256
-- Replaces: `curl -fsSL -o FILE URL && echo "SHA256  FILE" | sha256sum -c` (shell)
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local usage = "usage: download.luau URL FILE SHA256"
local url, file = assert(argv[1], usage), assert(argv[2], usage)
local expected = string.lower(assert(argv[3], usage))
assert(#expected == 64 and string.find(expected, "%X") == nil, "SHA256 must be 64 hexadecimal characters")

local LIMIT = 16 * 1024 * 1024 -- hash.sha256 takes no more

local function location(response: http.Response, from: string): string
    for _, header in response.headers do
        if header.name == "location" then
            local isPath = string.sub(header.value, 1, 1) == "/"
            return if isPath then (string.match(from, "^%a+://[^/?]+") or from) .. header.value else header.value
        end
    end
    error(`{from} redirects without a location`, 0)
end

local parts: {string} = {}
task.with_timeout(ctx, 300, function()
    task.scope(ctx, function(scope)
        -- max_redirects refuses another host, and release downloads often use one.
        local response = http.request(ctx, scope, url)
        local hops = 0
        while table.find({301, 302, 303, 307, 308}, response.status) ~= nil do
            hops += 1
            response.close()
            assert(hops <= 5, "more than 5 redirects")
            url = location(response, url)
            response = http.request(ctx, scope, url)
        end
        assert(response.status == 200, `GET {url} returned {response.status}`)
        local size = 0
        for chunk in response.read do
            size += #chunk
            assert(size <= LIMIT, "the file is larger than 16 MiB")
            table.insert(parts, chunk)
        end
    end)
end)

local contents = table.concat(parts)
local actual = hash.sha256(contents)
assert(actual == expected, `{file} was not written: expected SHA-256 {expected}, got {actual}`)
fs.write(ctx, file, contents)
io.write_line(ctx, `{file}: {#contents} bytes, SHA-256 matches`)
