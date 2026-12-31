--!strict
-- fino: script
-- Print the latest release of a GitHub repository, with its date and files.
-- Set GITHUB_TOKEN for a private repository or a higher rate limit.
-- Exits with 1 when there is no release, and 2 for wrong usage.
-- Usage: fino github-releases.luau [--base-url URL] OWNER/REPO
-- Replaces: `curl -fsS https://api.github.com/repos/OWNER/REPO/releases/latest | jq -r .tag_name` (shell)
local env = require("@fino/env")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local usage = "usage: github-releases.luau [--base-url URL] OWNER/REPO"
local base = "https://api.github.com"
local repository = argv[1]
if repository == "--base-url" then
    base = string.gsub(argv[2] or process.exit(ctx, 2, usage), "/+$", "")
    repository = argv[3]
end
if repository == nil or string.find(repository, "^[%w._-]+/[%w._-]+$") == nil then
    process.exit(ctx, 2, usage)
end

local headers: {http.Header} = {
    {name = "accept", value = "application/vnd.github+json"},
    {name = "user-agent", value = "github-releases"}, -- GitHub refuses a request without one
}
local token = env.get(ctx, "GITHUB_TOKEN") or ""
if token ~= "" then
    table.insert(headers, {name = "authorization", value = "Bearer " .. token})
end

local status = 0
local parts: {string} = {}
task.with_timeout(ctx, 30, function()
    task.scope(ctx, function(scope)
        -- GitHub redirects a renamed repository to its new address on the same host.
        local url = `{base}/repos/{repository}/releases/latest`
        local response = http.request(ctx, scope, url, {headers = headers, max_redirects = 3})
        status = response.status
        for chunk in response.read do
            table.insert(parts, chunk)
        end
    end)
end)
if status == 404 then
    process.exit(ctx, 1, `{repository} has no release, or you cannot see it`)
elseif status ~= 200 then
    error(`GitHub returned {status} for {repository}: {table.concat(parts)}`, 0)
end

local release = json.decode(table.concat(parts)) ::
    {tag_name: string, published_at: unknown, assets: {{browser_download_url: string}}}
local published = release.published_at
io.write_line(ctx, `{release.tag_name} {if type(published) == "string" then string.sub(published, 1, 10) else "no date"}`)
for _, asset in release.assets do
    io.write_line(ctx, asset.browser_download_url)
end
