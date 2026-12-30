--!strict
-- fino: script
-- Fetches from a pipe that never ends, for fetch.test.luau to interrupt. The
-- arguments are what to fetch, the URL and the cache directory.
local fetch = require("../lib/fetch")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

local cache: fetch.Cache = {ctx = ctx, directory = argv[3], offline = false, log = function() end}
local sha256 = ("0"):rep(64)
if argv[1] == "bench" then
    fetch.fetch_upstream_bench(cache, {url = argv[2], sha256 = sha256}, {prefix = "", threshold = 0})
else
    fetch.download(cache, argv[2], `{cache.directory}/data/canada.json`, sha256)
end
