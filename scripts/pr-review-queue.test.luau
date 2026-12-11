--!strict
local io = require("@fino/io-types")
local process = require("@fino/process")
local test = require("@fino/test")
local queue = require("./pr-review-queue")

local function context(stdout: string, status: number, stderr: string?): (io.OutputContext & process.Context, {string})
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
                test.equal(argv[8], "repos/joshrotenberg/fino/pulls?state=open&sort=created&direction=asc&per_page=100")
                return {
                    success = status == 0,
                    status = status,
                    stdout = stdout,
                    stderr = stderr,
                    ["stdin-bytes"] = 0,
                    ["stdin-complete"] = true,
                }
            end,
        },
    }, lines
end

return {
    ["reports an empty queue"] = function()
        local ctx, lines = context("[]\n", 0)
        queue.main(ctx, {})
        test.equal(table.concat(lines, "\n"), "No open pull requests.")
    end,
    ["prints draft and ready rows from multiple pages with their exact heads"] = function()
        local draft = "a0123456789bcdefa0123456789bcdefa0123456"
        local ready = "fedcba9876543210fedcba9876543210fedcba98"
        local stdout = ([[
[{"number":30,"isDraft":false,"title":"Ready 🔧","headRefOid":"%s"}]
[{"number":4,"isDraft":true,"title":"Draft\tfor review","headRefOid":"%s"}]
]]):format(ready, draft)
        local ctx, lines = context(stdout, 0)
        queue.main(ctx, {})
        test.equal(#lines, 2)
        test.equal(lines[1], ("#4\tdraft\t%s\t\"Draft\\tfor review\""):format(draft))
        test.equal(lines[2], ("#30\tready\t%s\t\"Ready 🔧\""):format(ready))
    end,
    ["fails a gh error even when gh has already printed a page"] = function()
        local ctx, lines = context("[]\n", 1, "gh: Bad credentials\n")
        test.throws(function()
            queue.main(ctx, {})
        end, "gh exited with status 1: gh: Bad credentials")
        test.equal(#lines, 0)
    end,
    ["rejects a malformed page before printing the queue"] = function()
        local ctx, lines = context("[]\n{}\n", 0)
        test.throws(function()
            queue.main(ctx, {})
        end, "expected a pull request page")
        test.equal(#lines, 0)
    end,
}
