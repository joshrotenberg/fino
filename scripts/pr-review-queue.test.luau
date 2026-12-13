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

type Reply = {stdout: string, failure: string?}
local function context(replies: {[string]: Reply}): (io.OutputContext & process.Context, {string})
    local lines: {string} = {}
    return {
        io = {
            ["write-line"] = function(line: string)
                table.insert(lines, line)
            end,
        },
        process = {
            run = function(argv: process.Args): process.RunResult
                test.equal(table.concat(argv, " ", 1, 7), "gh api --hostname github.com --method GET --paginate")
                local reply = assert(replies[argv[8]], "unexpected endpoint: " .. argv[8])
                return {
                    success = not reply.failure,
                    status = if reply.failure then 1 else 0,
                    stdout = reply.stdout,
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

local function comment(number: number, id: number, kind: string, sha: string, owner: string, role: string): string
    local header = ("Fino queue: %s %s | %s"):format(kind, sha, owner)
    return json.encode({{header = header, role = role, url = url(number, id)}})
end

return {
    ["reports an empty queue"] = function()
        local ctx, lines = context({[pulls] = {stdout = "[]\n"}})
        queue.main(ctx, {})
        test.equal(table.concat(lines, "\n"), "No open pull requests.")
    end,
    ["reports unreviewed, held, replaced, cleared and discussion-only heads"] = function()
        local ctx, lines = context({
            [pulls] = {stdout = table.concat({
                page(5, true, head, "Discuss\tthis"), page(2, false, head, "Held"),
                page(3, false, head, "Updated"), page(1, false, head, "New 🔧"), page(4, false, head, "Fixed"),
            }, "\n")},
            [comments(1)] = {stdout = comment(1, 1, "clear", head, "outsider", "CONTRIBUTOR")},
            [comments(2)] = {stdout = comment(2, 1, "hold", head, "CLI worker", "OWNER")},
            [comments(3)] = {stdout = comment(3, 1, "hold", previous, "CLI worker", "OWNER")},
            [comments(4)] = {stdout = table.concat({
                comment(4, 1, "hold", head, "CLI worker", "OWNER"),
                comment(4, 2, "clear", head, "merge coordinator", "COLLABORATOR"),
                comment(4, 3, "hold", previous, "other worker", "OWNER"),
            }, "\n")},
            [comments(5)] = {stdout = comment(5, 1, "discuss", head, "maintainer", "OWNER")},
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
            [comments(2)] = {stdout = comment(2, 1, "clear", head, "coordinator", "OWNER")},
            [comments(3)] = {stdout = comment(3, 1, "clear", previous, "coordinator", "OWNER")},
        })
        queue.main(ctx, {})
        test.equal(lines[1], ('#1\tdraft\t%s\t"Draft"\tawait handoff\tPR owner\t-\t-'):format(head))
        test.equal(lines[2], ('#2\tdraft\t%s\t"Cleared draft"\tmark ready\tPR owner\t%s\t%s'):format(head, head, url(2, 1)))
        test.equal(lines[3], ('#3\topen\t%s\t"Changed"\tneeds fresh review\tcoordinator\t%s\t%s'):format(head, previous, url(3, 1)))
    end,
    ["isolates a malformed handoff and accepts a later correction"] = function()
        local invalid = comment(2, 2, "hold", "bad", "worker", "OWNER")
        local held = comment(2, 4, "hold", head, "worker", "OWNER")
        local replies: {[string]: Reply} = {
            [pulls] = {stdout = page(1, false, head, "First") .. "\n" .. page(2, false, head, "Held")},
            [comments(1)] = {stdout = "[]"},
            [comments(2)] = {stdout = comment(2, 1, "clear", head, "coordinator", "OWNER") .. "\n" .. invalid
                .. "\n" .. comment(2, 3, "clear", previous, "coordinator", "OWNER")},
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
    ["flags malformed marker prefixes and ignores ordinary conversation"] = function()
        local prefix = comment(1, 1, "clear", head, "merger", "OWNER")
        for header, action in {
            [" Fino queue: hold " .. head .. " | worker"] = "correct handoff",
            ["Fino queue hold " .. head .. " | worker"] = "correct handoff",
            ["Fino queue fixtures passed"] = "cleared for merge",
            ["Discuss a Fino queue: hold marker"] = "cleared for merge",
        } do
            local last = json.encode({{header = header, role = "OWNER", url = url(1, 2)}})
            local ctx, lines = context({
                [pulls] = {stdout = page(1, false, head, "One")},
                [comments(1)] = {stdout = prefix .. "\n" .. last},
            })
            queue.main(ctx, {})
            test.equal(lines[1]:split("\t")[5], action)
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
