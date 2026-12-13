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

local function fetchRows(ctx: process.Context, endpoint: string, filter: string): {unknown}
    local result = process.run(ctx, {
        "gh", "api", "--hostname", "github.com", "--method", "GET", "--paginate",
        endpoint, "--jq", filter,
    }, {["timeout-ms"] = 30_000, env = {GH_PROMPT_DISABLED = "1"}})
    if not result.success then
        local diagnostic = (result.stderr or ""):gsub("%s+$", "")
        error(("gh exited with status %d: %s"):format(result.status, diagnostic))
    end
    local output = assert(result.stdout, "gh output was not captured")
    assert(output:find("%S"), "gh returned no pages for " .. endpoint)
    local rows: {unknown} = {}
    for line in output:gmatch("[^\r\n]+") do
        local page = json.decode(line)
        assert(type(page) == "table" and json.is_array(page), "expected a GitHub page")
        for _, row in ipairs(page :: {unknown}) do
            table.insert(rows, row)
        end
    end
    return rows
end

type Decision = {kind: string, head: string?, owner: string, url: string}

local function isHandoff(header: string): boolean
    local tail = header:lower():match("^%s*fino%s+queue(.*)$")
    if not tail then return false end
    local word = tail:match("^%s+(%a+)")
    return tail:match("^%s*:") ~= nil or word == "hold" or word == "clear" or word == "discuss"
end

local function decisionFor(ctx: process.Context, pull: PullRequest): Decision?
    local comments = fetchRows(ctx, ("repos/joshrotenberg/fino/issues/%d/comments?per_page=100"):format(pull.number),
        [=[[.[] | {header: (.body | split("\n") | first), role: .author_association, url: .html_url}]]=])
    local current: Decision? = nil
    local latest: Decision? = nil
    -- GitHub returns issue comments in ascending ID order, including across pages.
    for _, value in comments do
        assert(type(value) == "table", "expected a PR comment")
        local row = value :: {[string]: unknown}
        if row.role == "OWNER" or row.role == "MEMBER" or row.role == "COLLABORATOR" then
            assert(type(row.header) == "string" and type(row.url) == "string", "invalid queue comment")
            if not isHandoff(row.header) then continue end
            local kind, head, owner = row.header:match("^Fino queue: (%a+) (%x+) | (.-)%s*$")
            if (kind == "hold" or kind == "clear" or kind == "discuss") and head and #head == 40
                and owner and owner:find("%S") and not owner:find("%c") then
                local decision: Decision = {kind = kind, head = head:lower(), owner = owner, url = row.url}
                latest = decision
                if decision.head == pull.headRefOid:lower() then current = decision end
            else
                -- Never advertise an earlier clearance past an unreadable decision.
                local invalid: Decision = {kind = "invalid", head = nil, owner = "coordinator", url = row.url}
                current = invalid
            end
        end
    end
    return current or latest
end

local function queueLine(pull: PullRequest, decision: Decision?): string
    local state = if pull.isDraft then "draft" else "open"
    local action = if pull.isDraft then "await handoff" else "needs review"
    local owner = if pull.isDraft then "PR owner" else "coordinator"
    if decision then
        if decision.kind == "invalid" then
            action, owner = "correct handoff", decision.owner
        elseif decision.head ~= pull.headRefOid:lower() then
            action = "needs fresh review"
        elseif decision.kind == "clear" and pull.isDraft then
            action = "mark ready"
        else
            action = if decision.kind == "hold" then "held for fix"
                elseif decision.kind == "discuss" then "await decision"
                else "cleared for merge"
            owner = decision.owner
        end
    end
    return table.concat({
        ("#%d"):format(pull.number), state, pull.headRefOid, json.encode(pull.title), action, owner,
        if decision and decision.head then decision.head else "-", if decision then decision.url else "-",
    }, "\t")
end

local function main(ctx: ioTypes.OutputContext & process.Context, argv: process.Args)
    assert(#argv == 0, "usage: fino scripts/pr-review-queue.luau")
    local pulls: {PullRequest} = {}
    for _, value in fetchRows(ctx, "repos/joshrotenberg/fino/pulls?state=open&sort=created&direction=asc&per_page=100",
        "[.[] | {number, isDraft: .draft, title, headRefOid: .head.sha}]") do
        table.insert(pulls, readPullRequest(value))
    end
    table.sort(pulls, function(left: PullRequest, right: PullRequest)
        return left.number < right.number
    end)

    if #pulls == 0 then
        io["write-line"](ctx, "No open pull requests.")
        return
    end
    -- Finish all API reads before printing any rows. A partial queue can hide a hold.
    local lines: {string} = {}
    for _, pull in ipairs(pulls) do
        table.insert(lines, queueLine(pull, decisionFor(ctx, pull)))
    end
    for _, line in lines do io["write-line"](ctx, line) end
end

return {main = main}
