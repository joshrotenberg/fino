--!strict
-- fino: script
-- Download a file and keep it only when its SHA-256 matches.
-- Follows up to 5 redirects, also to another host. Files can have up to 16 MiB.
-- Exits with 1 when the digest differs, and 2 for wrong usage.
-- Usage: fino download.luau URL FILE SHA256
-- Replaces: `curl -fsSL -o FILE URL && echo "SHA256  FILE" | sha256sum -c` (shell)
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)
local usage = "usage: download.luau URL FILE SHA256"
if #argv < 2 then process.exit(ctx, 2, usage) end
local url, file = argv[1], argv[2]
local expected = string.lower(argv[3] or process.exit(ctx, 2, usage))
if #expected ~= 64 or string.find(expected, "%X") then process.exit(ctx, 2, "SHA256 must be 64 hexadecimal characters") end

-- A location can be a full URL, start at the host, or be relative to the page.
local function following(response: http.Response, from: string): string
    for _, header in response.headers do
        if header.name == "location" then
            local target = string.gsub(header.value, "#.*$", "")
            local kept = if string.find(target, "^%a[%w+.-]*:") then "^" -- nothing of the old URL
                elseif string.find(target, "^//") then "^%a+:"
                elseif string.find(target, "^/") then "^%a+://[^/?]+"
                elseif string.find(target, "^%?") then "^[^?]+"
                else "^%a+://[^?]*/"
            return (string.match(from, kept) or from .. "/") .. target
        end
    end
    error(`{from} redirects without a location`, 0)
end

local parts: {string} = {}
task.with_timeout(ctx, 300, function()
    task.scope(ctx, function(scope)
        -- max_redirects refuses another host, and release downloads often use one.
        local response, hops = http.request(ctx, scope, url), 0
        while table.find({301, 302, 303, 307, 308}, response.status) ~= nil do
            hops += 1
            response.close()
            assert(hops <= 5, "more than 5 redirects")
            url = following(response, url)
            response = http.request(ctx, scope, url)
        end
        assert(response.status == 200, `GET {url} returned {response.status}`)
        local size = 0
        for chunk in response.read do
            size += #chunk
            assert(size <= 16 * 1024 * 1024, "the file is larger than 16 MiB, the limit of hash.sha256")
            table.insert(parts, chunk)
        end
    end)
end)
local contents = table.concat(parts)
local actual = hash.sha256(contents)
if actual ~= expected then
    process.exit(ctx, 1, `{file} was not written: expected SHA-256 {expected}, got {actual}`)
end
fs.write(ctx, file, contents)
io.write_line(ctx, `{file}: {#contents} bytes, SHA-256 matches`)
