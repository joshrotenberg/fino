--!strict
local io = require("@fino/io-types")
local json = require("@fino/json")
local process = require("@fino/process")
local test = require("@fino/test")
local queue = require("./pr-review-queue")

local pulls = "repos/joshrotenberg/fino/pulls?state=open&sort=created&direction=asc&per_page=100"
local function comments(number: number): string
    return ("repos/joshrotenberg/fino/issues/%d/comments?per_page=100"):format(number)
end

type Reply = {stdout: string, failure: string?, later: string?}
local function context(replies: {[string]: Reply}, refreshed: string?, projection: process.Context?): (io.OutputContext & process.Context, {string})
    local lines: {string} = {}
    local reads: {[string]: number} = {}
    return {
        io = {
            ["write-line"] = function(line: string)
                table.insert(lines, line)
            end,
        },
        process = {
            run = function(argv: process.Args): process.RunResult
                test.equal(table.concat(argv, " ", 1, 6), "gh api --hostname github.com --method GET")
                test.equal(argv[7], if argv[8] == pulls then "--paginate" else "--paginate=false")
                local key = argv[8]:gsub("&page=%d+$", "")
                local reply = assert(replies[key], "unexpected endpoint: " .. argv[8])
                if key == pulls or argv[8]:match("&page=1$") then reads[key] = (reads[key] or 0) + 1 end
                local repeated = reads[key] > 1
                local stdout = if repeated and reply.later then reply.later else reply.stdout
                if argv[8] == pulls then
                    if repeated and refreshed then stdout = refreshed end
                else
                    local page = assert(tonumber(argv[8]:match("&page=(%d+)$")))
                    local parts = stdout:gsub("%s+$", ""):split("\n")
                    local data = parts[page] or "[]"
                    if projection then return process.run(projection, {"jq", "-c", argv[10]}, {input = data}) end
                    stdout = ('{"more":%s,"rows":%s}'):format(tostring(page < #parts), data)
                end
                return {
                    success = not reply.failure,
                    status = if reply.failure then 1 else 0,
                    stdout = stdout,
                    stderr = reply.failure,
                    ["stdin-bytes"] = 0,
                    ["stdin-complete"] = true,
                }
            end,
        },
    }, lines
end

local head = "a0123456789bcdefa0123456789bcdefa0123456"
local previous = "fedcba9876543210fedcba9876543210fedcba98"

local function page(number: number, draft: boolean, sha: string, title: string): string
    return json.encode({{number = number, isDraft = draft, title = title, headRefOid = sha}})
end

local function url(number: number, id: number): string
    return ("https://github.com/joshrotenberg/fino/pull/%d#issuecomment-%d"):format(number, id)
end

local function comment(number: number, id: number, kind: string, sha: string, owner: string): string
    local header = ("Fino queue: %s %s | %s"):format(kind, sha, owner)
    return json.encode({{header = header, url = url(number, id)}})
end

return {
    ["reports an empty queue"] = function()
        local ctx, lines = context({[pulls] = {stdout = "[]\n"}})
        queue.main(ctx, {})
        test.equal(table.concat(lines, "\n"), "No open pull requests.")
    end,
    ["notices a PR opened during an initially empty scan"] = function()
        local ctx, lines = context({[pulls] = {stdout = "[]"}}, page(1, false, head, "New"))
        queue.main(ctx, {})
        test.equal(lines[1], ('#1\topen\t%s\t"New"\trefresh queue\tcoordinator\t-\t-'):format(head))
    end,
    ["reports unreviewed, held, replaced, cleared and discussion-only heads"] = function()
        local ctx, lines = context({
            [pulls] = {stdout = table.concat({
                page(5, true, head, "Discuss\tthis"), page(2, false, head, "Held"),
                page(3, false, head, "Updated"), page(1, false, head, "New 🔧"), page(4, false, head, "Fixed"),
            }, "\n")},
            [comments(1)] = {stdout = "[]"},
            [comments(2)] = {stdout = comment(2, 1, "hold", head, "CLI worker")},
            [comments(3)] = {stdout = comment(3, 1, "hold", previous, "CLI worker")},
            [comments(4)] = {stdout = table.concat({
                comment(4, 1, "hold", head, "CLI worker"),
                comment(4, 2, "clear", head, "merge coordinator"),
                comment(4, 3, "hold", previous, "other worker"),
            }, "\n")},
            [comments(5)] = {stdout = comment(5, 1, "discuss", head, "maintainer")},
        })
        queue.main(ctx, {})
        test.equal(#lines, 5)
        test.equal(lines[1], ('#1\topen\t%s\t"New 🔧"\tneeds review\tcoordinator\t-\t-'):format(head))
        test.equal(lines[2], ('#2\topen\t%s\t"Held"\theld for fix\tCLI worker\t%s\t%s'):format(head, head, url(2, 1)))
        test.equal(lines[3], ('#3\topen\t%s\t"Updated"\tneeds fresh review\tcoordinator\t%s\t%s'):format(head, previous, url(3, 1)))
        test.equal(lines[4], ('#4\topen\t%s\t"Fixed"\tcleared for merge\tmerge coordinator\t%s\t%s'):format(head, head, url(4, 2)))
        test.equal(lines[5], ('#5\tdraft\t%s\t"Discuss\\tthis"\tawait decision\tmaintainer\t%s\t%s'):format(head, head, url(5, 1)))
    end,
    ["keeps drafts out of the merge queue and never clears a replacement head"] = function()
        local ctx, lines = context({
            [pulls] = {stdout = page(1, true, head, "Draft") .. "\n" .. page(2, true, head, "Cleared draft") .. "\n" .. page(3, false, head, "Changed")},
            [comments(1)] = {stdout = "[]"},
            [comments(2)] = {stdout = comment(2, 1, "clear", head, "coordinator")},
            [comments(3)] = {stdout = comment(3, 1, "clear", previous, "coordinator")},
        })
        queue.main(ctx, {})
        test.equal(lines[1], ('#1\tdraft\t%s\t"Draft"\tawait handoff\tPR owner\t-\t-'):format(head))
        test.equal(lines[2], ('#2\tdraft\t%s\t"Cleared draft"\tmark ready\tPR owner\t%s\t%s'):format(head, head, url(2, 1)))
        test.equal(lines[3], ('#3\topen\t%s\t"Changed"\tneeds fresh review\tcoordinator\t%s\t%s'):format(head, previous, url(3, 1)))
    end,
    ["selects decisions against heads after the scan"] = function()
        local function records(number: number): string
            return comment(number, 1, "clear", previous, "merger") .. "\n" .. comment(number, 2, "hold", head, "worker")
        end
        local ctx, lines = context({
            [pulls] = {stdout = page(1, false, previous, "Replaced") .. "\n" .. page(2, false, previous, "Closed")},
            [comments(1)] = {stdout = records(1)}, [comments(2)] = {stdout = records(2)},
        }, page(1, true, head, "Replaced") .. "\n" .. page(3, false, head, "New"))
        queue.main(ctx, {})
        test.equal(#lines, 2)
        test.equal(lines[1], ('#1\tdraft\t%s\t"Replaced"\theld for fix\tworker\t%s\t%s'):format(head, head, url(1, 2)))
        test.equal(lines[2], ('#3\topen\t%s\t"New"\trefresh queue\tcoordinator\t-\t-'):format(head))
    end,
    ["rechecks a candidate clearance for a same-head edit or withdrawal"] = function()
        local clear = comment(1, 1, "clear", head, "coordinator")
        for replacement, expected in {
            [comment(1, 1, "hold", head, "worker")] = "held for fix",
            [clear .. "\n" .. comment(1, 2, "hold", head, "worker")] = "held for fix",
            ["[]"] = "needs review",
        } do
            local ctx, lines = context({
                [pulls] = {stdout = page(1, false, head, "One")},
                [comments(1)] = {stdout = clear, later = replacement},
            })
            queue.main(ctx, {})
            test.equal(lines[1]:split("\t")[5], expected)
        end
    end,
    ["isolates a malformed handoff and accepts a later correction"] = function()
        local invalid = comment(2, 2, "hold", "bad", "worker")
        local held = comment(2, 4, "hold", head, "worker")
        local replies: {[string]: Reply} = {
            [pulls] = {stdout = page(1, false, head, "First") .. "\n" .. page(2, false, head, "Held")},
            [comments(1)] = {stdout = "[]"},
            [comments(2)] = {stdout = comment(2, 1, "clear", head, "coordinator") .. "\n" .. invalid
                .. "\n" .. comment(2, 3, "clear", previous, "coordinator")},
        }
        local ctx, lines = context(replies)
        queue.main(ctx, {})
        test.equal(#lines, 2)
        test.equal(lines[2], ('#2\topen\t%s\t"Held"\tcorrect handoff\tcoordinator\t-\t%s'):format(head, url(2, 2)))
        replies[comments(2)].stdout ..= "\n" .. held
        local fixed, after = context(replies)
        queue.main(fixed, {})
        test.equal(after[2], ('#2\topen\t%s\t"Held"\theld for fix\tworker\t%s\t%s'):format(head, head, url(2, 4)))
    end,
    ["filters raw GitHub comments before capture and preserves malformed markers"] = function(host: process.Context)
        local function raw(header: string, role: string, id: number): {[string]: string}
            return {body = header, author_association = role, html_url = url(1, id)}
        end
        -- Run the actual --jq expression from the gh invocation on raw API input.
        for header, expected in {
            [" Fino queue: hold " .. head .. " | worker"] = "correct handoff",
            ["Fino queue hold " .. head .. " | worker"] = "correct handoff",
            ["Fino queue; hold " .. head .. " | worker"] = "correct handoff",
            ["Fino queue： hold " .. head .. " | worker"] = "correct handoff",
            ["Fino queuehold " .. head .. " | worker"] = "correct handoff",
            ["Fino queue fixtures passed"] = "cleared for merge",
        } do
            local rows = {
                raw("Fino queue: clear " .. head .. " | coordinator", "OWNER", 1),
                raw(header, "COLLABORATOR", 2),
                raw("Fino queue: hold " .. head .. " | stranger", "CONTRIBUTOR", 3),
            }
            -- Ordinary comments can exceed the complete subprocess capture budget.
            for i = 1, 20 do table.insert(rows, raw(string.rep("x", 60000), "MEMBER", i + 3)) end
            local ctx, lines = context({
                [pulls] = {stdout = page(1, false, head, "One")}, [comments(1)] = {stdout = json.encode(rows)},
            }, nil, host)
            queue.main(ctx, {})
            test.equal(lines[1]:split("\t")[5], expected)
        end
    end,
    ["bounds marked comment pages and keeps oversized evidence until corrected"] = function(host: process.Context)
        local rows = {}
        for i = 1, 100 do
            table.insert(rows, {body = "Fino queue: clear " .. head .. " | " .. string.rep("x", 16000),
                author_association = "OWNER", html_url = url(1, i)})
        end
        local first = json.encode(rows)
        local last = json.encode({{body = "Fino queue: hold " .. head .. " | worker",
            author_association = "OWNER", html_url = url(1, 101)}})
        for _, corrected in {false, true} do
            local pages = if corrected then first .. "\n" .. last else first
            local ctx, lines = context({[pulls] = {stdout = page(1, false, head, "One")}, [comments(1)] = {stdout = pages}}, nil, host)
            queue.main(ctx, {})
            local fields = lines[1]:split("\t")
            test.equal(fields[5], if corrected then "held for fix" else "correct handoff")
            test.equal(fields[8], url(1, if corrected then 101 else 100))
        end
    end,
    ["fails a gh error even when gh has already printed a page"] = function()
        local ctx, lines = context({[pulls] = {stdout = "[]\n", failure = "gh: Bad credentials\n"}})
        test.throws(function() queue.main(ctx, {}) end, "gh exited with status 1: gh: Bad credentials")
        test.equal(#lines, 0)
    end,
    ["fails malformed data and late comment errors before printing anything"] = function()
        local ctx, lines = context({[pulls] = {stdout = "[]\n{}\n"}})
        test.throws(function() queue.main(ctx, {}) end, "expected a GitHub page")
        test.equal(#lines, 0)
        local mixed, partial = context({
            [pulls] = {stdout = page(1, false, head, "First") .. "\n" .. page(2, false, head, "Last")},
            [comments(1)] = {stdout = "[]"}, [comments(2)] = {stdout = "[]", failure = "rate limited"},
        })
        test.throws(function() queue.main(mixed, {}) end, "rate limited")
        test.equal(#partial, 0)
    end,
}
