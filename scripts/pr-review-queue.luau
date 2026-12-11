--!strict
local io = require("@fino/io")
local ioTypes = require("@fino/io-types")
local json = require("@fino/json")
local process = require("@fino/process")

type PullRequest = {number: number, isDraft: boolean, title: string, headRefOid: string}

local function readPullRequest(value: unknown): PullRequest
    assert(type(value) == "table", "expected a pull request object")
    local row = value :: {[string]: unknown}
    local number = row.number
    local isDraft = row.isDraft
    local title = row.title
    local head = row.headRefOid
    assert(type(number) == "number" and number > 0 and number % 1 == 0, "invalid pull request number")
    assert(type(isDraft) == "boolean", "missing pull request draft status")
    assert(type(title) == "string", "missing pull request title")
    assert(type(head) == "string" and #head == 40 and head:match("^%x+$") ~= nil, "invalid pull request head SHA")
    return {number = number, isDraft = isDraft, title = title, headRefOid = head}
end

local function main(ctx: ioTypes.OutputContext & process.Context, argv: process.Args)
    assert(#argv == 0, "usage: fino scripts/pr-review-queue.luau")
    local result = process.run(ctx, {
        "gh", "api", "--hostname", "github.com", "--method", "GET", "--paginate",
        "repos/joshrotenberg/fino/pulls?state=open&sort=created&direction=asc&per_page=100",
        "--jq", "[.[] | {number, isDraft: .draft, title, headRefOid: .head.sha}]",
    }, {["timeout-ms"] = 30_000, env = {GH_PROMPT_DISABLED = "1"}})
    if not result.success then
        local diagnostic = (result.stderr or ""):gsub("%s+$", "")
        error(("gh exited with status %d: %s"):format(result.status, diagnostic))
    end

    local output = assert(result.stdout, "gh output was not captured")
    assert(output:find("%S"), "gh returned no pull request pages")
    local pulls: {PullRequest} = {}
    -- gh prints each filtered page as a single JSON array on its own line.
    for line in output:gmatch("[^\r\n]+") do
        local page = json.decode(line)
        assert(type(page) == "table" and json.is_array(page), "expected a pull request page")
        for _, value in ipairs(page :: {unknown}) do
            table.insert(pulls, readPullRequest(value))
        end
    end
    table.sort(pulls, function(left: PullRequest, right: PullRequest)
        return left.number < right.number
    end)

    if #pulls == 0 then
        io["write-line"](ctx, "No open pull requests.")
        return
    end
    for _, pull in ipairs(pulls) do
        local state = if pull.isDraft then "draft" else "ready"
        io["write-line"](ctx, ("#%d\t%s\t%s\t%s"):format(pull.number, state, pull.headRefOid, json.encode(pull.title)))
    end
end

return {main = main}
