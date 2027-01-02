--!strict
-- fino: script
-- Print the latest release of a GitHub repository, with its date and files.
-- Set GITHUB_TOKEN for a private repository or a higher rate limit.
-- Exits with 1 when there is no release, and 2 for wrong usage or when GitHub cannot answer.
-- Usage: fino github-releases.luau [--base-url URL] OWNER/REPO
-- Replaces: `curl -fsS https://api.github.com/repos/OWNER/REPO/releases/latest | jq -r .tag_name` (shell)
local cli = require("@fino/cli")
local env = require("@fino/env")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local function repositoryName(text: string): string
    return if string.find(text, "^[%w._-]+/[%w._-]+$") then text else error(`expected OWNER/REPO, got '{text}'`, 0)
end

local args = cli.parse(ctx, argv, {
    name = "github-releases",
    about = "Print the latest release of a GitHub repository, with its date and files.",
    arguments = {repository = cli.custom(repositoryName, {placeholder = "OWNER/REPO"})},
    options = {
        base_url = cli.string({default = "https://api.github.com", placeholder = "URL", help = "The API of another GitHub server"}),
    },
})
local base, repository = string.gsub(args.base_url, "/+$", ""), args.repository

local headers: {http.Header} = {
    {name = "accept", value = "application/vnd.github+json"},
    {name = "user-agent", value = "github-releases"}, -- GitHub refuses a request without one
}
local token = env.get(ctx, "GITHUB_TOKEN") or ""
if token ~= "" then
    table.insert(headers, {name = "authorization", value = "Bearer " .. token})
end

-- GitHub redirects a renamed repository to its new address on the same host.
local url = `{base}/repos/{repository}/releases/latest`
local sent, reply = pcall(function() return http.fetch(ctx, url, {headers = headers, max_redirects = 3, timeout = 30}) end)
if not sent then process.exit(ctx, 2, `GET {url}: {string.match(tostring(reply), "[^\n]+")}`) end
if reply.status == 404 then
    process.exit(ctx, 1, `{repository} has no release, or you cannot see it`)
elseif reply.status ~= 200 then
    process.exit(ctx, 2, `GitHub returned {reply.status} for {repository}: {reply.body}`)
end

local parsed, decoded = pcall(json.decode, reply.body)
if not parsed then process.exit(ctx, 2, `GET {url}: {string.match(tostring(decoded), "[^\n]+")}`) end
local release = decoded ::
    {tag_name: string, published_at: unknown, assets: {{browser_download_url: string}}}
local published = release.published_at
io.write_line(ctx, `{release.tag_name} {if type(published) == "string" then string.sub(published, 1, 10) else "no date"}`)
for _, asset in release.assets do
    io.write_line(ctx, asset.browser_download_url)
end
