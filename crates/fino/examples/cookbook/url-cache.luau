--!strict
-- fino: script
-- Print a web page, and fetch it again only when the saved copy is old.
-- The default age is one hour. Standard error says where the page came from.
-- Exits with 1 when the page cannot be fetched, and 2 for wrong usage, such as a malformed URL.
-- Usage: fino url-cache.luau DATABASE URL [MAX_AGE_SECONDS]
-- Replaces: `find page.html -mmin -60 | grep -q . || curl -fsS -o page.html URL` (shell)
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local process = require("@fino/process")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)

local usage = "usage: url-cache.luau DATABASE URL [MAX_AGE_SECONDS]"
if #argv < 2 then process.exit(ctx, 2, usage) end
local database, url = argv[1], argv[2]
local maxAge = tonumber(argv[3] or "3600") or math.huge
if not (math.abs(maxAge) < math.huge) then process.exit(ctx, 2, `{argv[3]} is not a number of seconds`) end

local saved = sqlite.with_open(ctx, database, function(db)
    db:execute("CREATE TABLE IF NOT EXISTS pages (url TEXT PRIMARY KEY, body BLOB NOT NULL, fetched INTEGER NOT NULL)")
    return db:query("SELECT body FROM pages WHERE url = ? AND fetched > ?", {url, os.time() - maxAge}).rows[1]
end)
if saved ~= nil then
    io.write_error_line(ctx, "from the cache")
    io.write(ctx, buffer.tostring(saved[1] :: buffer))
    return
end

local sent, reply = pcall(function() return http.fetch(ctx, url, {max_redirects = 5, timeout = 30}) end)
if not sent then
    local invalid = string.find(tostring(reply), "http: invalid:", 1, true)
    process.exit(ctx, if invalid then 2 else 1, `GET {url}: {string.match(tostring(reply), "[^\n]+")}`)
end
if reply.status ~= 200 then
    process.exit(ctx, 1, `GET {url} returned {reply.status}`)
end

sqlite.with_open(ctx, database, function(db)
    -- A buffer, because a page can hold bytes that are not UTF-8 text.
    db:execute("INSERT OR REPLACE INTO pages VALUES (?, ?, ?)", {url, buffer.fromstring(reply.body), os.time()})
end)
io.write_error_line(ctx, "fetched")
io.write(ctx, reply.body)
