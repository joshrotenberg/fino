--!strict
-- The nightly job's verdict: known_main.luau against a results.json.
local command = require("../lib/command")
local fs = require("@fino/fs")
local json = require("../lib/ordered-json")
local known_main = require("../known_main")
local support = require("./support")
local test = require("@fino/test")

local contains = support.contains
local KNOWN: {known_main.Known} =
    {{row = "tasks-1000000", status = "timeout", match = "no result within", removed_by = "#1"}}

local function cell(row: string, runtime: string, status: string, problem: string): any
    return {row = row, runtime = runtime, status = status, problem = problem}
end

local TIMEOUT = cell("tasks-1000000", "fino-main", "timeout", "timeout: no result within 120 s")
local RIVAL = cell("tasks-1000000", "lune", "timeout", "timeout: no result within 120 s")

local function results(cells: {any}, changes: {baseline: boolean?, others: {string}?, rows: {any}?}?): any
    local given: {baseline: boolean?, others: {string}?, rows: {any}?} = changes or {}
    local failures: {string} = {}
    for _, one in cells do
        table.insert(failures, `{one.row} / {one.runtime}: {one.problem}`)
    end
    for _, other in given.others or {} do
        table.insert(failures, other)
    end
    return {
        runtimes = {{id = "fino-main", baseline = given.baseline == true}, {id = "lune"} :: any},
        rows = given.rows or {
            {id = "tasks-1000000", cells = {["fino-main"] = {}, lune = {}}},
            {id = "tasks-16000", cells = {["fino-main"] = {}, lune = {}}},
        },
        problem_cells = json.array(cells), unexpected_failures = json.array(failures),
    }
end

local function wrong(run: any, status: number, known: {known_main.Known}?, label: string?): {string}
    return (select(2, known_main.judge(run, known or KNOWN, label or "main", status)) :: any)
end

return {
    ["the committed list is valid and has one entry"] = function(ctx)
        local document = support.read_json(ctx, "known-main.json")
        test.equal(#known_main.known_problems(document), 0)
        test.equal(#document.known, 1)
        test.equal(document.known[1].row, "tasks-1000000")
        test.equal(document.known[1].status, "timeout")
    end,

    ["a run with only the listed failures passes"] = function()
        local report, reasons = known_main.judge(results({TIMEOUT}), KNOWN, "main", 1)
        test.equal(#reasons, 0)
        test.equal(#report, 1)
        test.equal(report[1].tonight, "fails as listed")
        test.equal(report[1].fine, true)
        local summary = known_main.summary(report, reasons, "main")
        contains(summary, "**Passed.**")
        contains(summary, "| `tasks-1000000` | timeout: “no result within” | #1 | fails as listed |")
    end,

    ["a new failure fails in any column"] = function()
        for _, new in {
            cell("tasks-16000", "fino-main", "failed", "failed: exit 1"),
            cell("tasks-16000", "lune", "timeout", "timeout: 120 s"),
        } do
            test.equal(wrong(results({TIMEOUT, new}), 1), {`new: tasks-16000 / {new.runtime}: {new.problem}`})
        end
        -- The same row failing for a rival is not main's known failure.
        test.equal(wrong(results({TIMEOUT, RIVAL}), 1), {"new: tasks-1000000 / lune: timeout: no result within 120 s"})
        -- A rival failing main's listed row does not stand in for main failing it.
        test.equal(wrong(results({RIVAL}), 1), {
            "tasks-1000000: no longer fails: remove this entry from known-main.json",
            "new: tasks-1000000 / lune: timeout: no result within 120 s",
        })
        test.equal(wrong(results({TIMEOUT}, {others = {"group vm stopped early: x"}}), 1), {"new: group vm stopped early: x"})
    end,

    ["a listed failure that is gone fails, so the list shrinks"] = function()
        local report, reasons = known_main.judge(results({}), KNOWN, "main", 0)
        test.equal(reasons, {"tasks-1000000: no longer fails: remove this entry from known-main.json"})
        test.equal(report[1].fine, false)
        contains(known_main.summary(report, reasons, "main"), "**Failed.**")
        test.equal(#wrong(results({}), 0, {}), 0)
    end,

    ["a listed failure that fails another way fails"] = function()
        test.equal(wrong(results({cell("tasks-1000000", "fino-main", "failed", "failed: exit 139")}), 1),
            {"tasks-1000000: fails another way: failed: exit 139"})
        test.equal(#wrong(results({cell("tasks-1000000", "fino-main", "timeout",
            "timeout: the server did not start")}), 1), 1)
    end,

    ["a run that cannot show the list fails"] = function()
        local empty = "results.json has no rows: the run measured nothing"
        test.equal(wrong(results({}, {rows = {}}), 0), {empty, "tasks-1000000: the row was not measured"})
        test.equal(wrong(results({}, {rows = {}}), 0, {}), {empty})
        test.equal(wrong(results({TIMEOUT}, {others = {"lute: unavailable: SHA-256 mismatch"}}), 1),
            {"new: lute: unavailable: SHA-256 mismatch"})
        test.equal(wrong(results({TIMEOUT}), 1, nil, "nightly"), {"the run has no Fino column labelled nightly"})
        contains(wrong(results({}, {baseline = true}), 0, {})[1], "--baseline")
        contains(wrong(results({}), 2, {})[1], "exited 2")
        contains(wrong(results({TIMEOUT}), 0)[1], "exited 0, but")
        contains(wrong(results({}), 1, {})[1], "exited 1, but")
    end,

    ["the list must name what removes each entry"] = function()
        local function count(change: (any) -> ()): number
            local entry = table.clone(KNOWN[1]) :: any
            change(entry)
            return #known_main.known_problems({known = json.array({entry})})
        end
        test.equal(count(function() end), 0)
        test.equal(#known_main.known_problems({known = json.array({})}), 0)
        test.equal(#known_main.known_problems(json.array({})), 1)
        assert(count(function(entry) entry.removed_by = " " end) > 0)
        assert(count(function(entry) entry.removed_by = nil end) > 0)
        assert(count(function(entry) entry.runtime = "lune" end) > 0)
        assert(count(function(entry) entry.status = "unranked" end) > 0)
        assert(#known_main.known_problems({known = json.array({KNOWN[1], KNOWN[1]})}) > 0)
    end,

    ["the command returns the verdict and prints the list"] = function(real)
        local function run(ctx: any, given: any, status: number): (number, string)
            local quiet, lines = support.quiet(ctx)
            local code = 0
            support.with_directory(quiet, function(directory)
                local file = `{directory}/results.json`
                if given ~= nil then
                    fs.write(quiet, file, json.encode(given, 0))
                end
                code = command.status_of(known_main.command, quiet,
                    {file, "--fino", "main", "--exit-status", tostring(status)})
            end)
            return code, table.concat(lines, "\n")
        end
        local code, printed = run(real, results({TIMEOUT}), 1)
        test.equal(code, 0)
        contains(printed, "Known failures of main (1):")
        contains(printed, "| `tasks-1000000` |")
        code, printed = run(real, results({}), 0)
        test.equal(code, 1)
        contains(printed, "no longer fails")
        code, printed = run(real, nil, 1) -- the scoreboard left nothing behind
        test.equal(code, 1)
        contains(printed, "left no readable results.json")
        contains(printed, "| `tasks-1000000` |")
    end,

    ["only known_main.luau reads the list"] = function(ctx)
        local files = {"scoreboard.luau", "yield_candidates.luau"}
        for _, directory in {"lib", "lib/groups"} do
            for _, name in support.names_in(ctx, `{support.HERE}/{directory}`) do
                if name:find("%.luau$") then
                    table.insert(files, `{directory}/{name}`)
                end
            end
        end
        assert(#files > 20)
        for _, file in files do
            local source = support.read(ctx, file):gsub("%-%-[^\n]*", "")
            support.lacks(source, "known-main.json")
            support.lacks(source, "/known_main")
        end
    end,
}
