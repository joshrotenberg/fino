--!strict
-- fino: script
-- Download a file and keep it only when its SHA-256 matches.
-- Follows up to 5 redirects, also to another host. Files can have up to 16 MiB.
-- Exits with 1 when the digest differs, and 2 for wrong usage or when the file cannot be downloaded or written.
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
local function following(reply: http.FetchResult, from: string): string
    for _, header in reply.headers do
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
    return process.exit(ctx, 2, `{from} redirects without a location`)
end

local downloaded, contents = pcall(task.with_timeout, ctx, 300, function(): string
    -- max_redirects refuses another host, and release downloads often use one.
    local reply, hops = http.fetch(ctx, url), 0
    while table.find({301, 302, 303, 307, 308}, reply.status) ~= nil do
        hops += 1
        if hops > 5 then process.exit(ctx, 2, "more than 5 redirects") end
        url = following(reply, url)
        reply = http.fetch(ctx, url)
    end
    if reply.status ~= 200 then process.exit(ctx, 2, `GET {url} returned {reply.status}`) end
    return reply.body
end)
if not downloaded then process.exit(ctx, 2, `GET {url}: {string.match(tostring(contents), "[^\n]+")}`) end
local actual = hash.sha256(contents)
if actual ~= expected then
    process.exit(ctx, 1, `{file} was not written: expected SHA-256 {expected}, got {actual}`)
end
if not pcall(fs.write, ctx, file, contents) then process.exit(ctx, 2, `cannot write {file}`) end
io.write_line(ctx, `{file}: {#contents} bytes, SHA-256 matches`)
