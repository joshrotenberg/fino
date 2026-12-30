--!strict
-- The manifest's expected failures: what an entry may say and what it excuses.
local manifest = require("../lib/manifest")
local support = require("./support")
local test = require("@fino/test")
local types = require("../lib/types")

local ENTRIES: {types.Expectation} = {
    {row = "http-*", runtime = "seal", status = "failed", match = "\\(exit 101\\)", reason = "seal exits"},
    {row = "tasks-1000000", runtime = "baseline-fino", status = "timeout", reason = "quadratic scheduler"},
}
local BASELINE = support.column("fino-main", "fino", true)
local CANDIDATE = support.column("fino-candidate", "fino")
local SEAL = support.column("seal")

local function judged(row: string, column: types.Runtime, cell: manifest.Judged): (manifest.Judged, string?)
    manifest.judge(cell, manifest.expectation_for(ENTRIES, row, column))
    return cell, manifest.cell_problem(cell, column.role)
end

local function timeout(): manifest.Judged
    return {status = "timeout", reason = "no result within 120 s"}
end

-- The one problem of a manifest whose only entry is this one, or "".
local function problem_of(entry: {[string]: any}): string
    local found = manifest.problems({runtimes = {lune = {}}, expected_failures = {entry}})
    assert(#found <= 1)
    return found[1] or ""
end

return {
    ["a matching failure is known"] = function()
        local cell, problem = judged("http-json-64", SEAL, {status = "failed", reason = "server exited (exit 101)"})
        test.equal(cell.expected, "seal exits")
        test.equal(manifest.is_unexpected(cell), false)
        test.equal(problem, nil)
    end,

    ["a different failure on a listed cell is unexpected"] = function()
        local cell = judged("http-json-64", SEAL, {status = "failed", reason = "3 of 9 responses were wrong"})
        test.equal(cell.expected, nil)
        test.equal(cell.expected_differs, "seal exits")
        test.equal(manifest.is_unexpected(cell), true)
        test.equal(manifest.is_unexpected((judged("http-json-64", SEAL, {status = "timeout", reason = "(exit 101)"}))), true)
    end,

    ["an unlisted timeout is unexpected"] = function()
        test.equal(manifest.is_unexpected((judged("tasks-16000", BASELINE, timeout()))), true)
    end,

    ["only the baseline column is excused"] = function()
        local cell, problem = judged("tasks-1000000", BASELINE, timeout())
        test.equal(cell.expected, "quadratic scheduler")
        test.equal(problem, nil)
        cell, problem = judged("tasks-1000000", CANDIDATE, timeout())
        test.equal(cell.expected, nil)
        test.equal(problem, "timeout: no result within 120 s")
        -- A Fino column that nobody named as the baseline is a build under test.
        test.equal(manifest.is_unexpected((judged("tasks-1000000", support.column("fino-main", "fino"), timeout()))), true)
        test.equal(manifest.is_unexpected((judged("tasks-1000000", support.column("lune"), timeout()))), true)
    end,

    ["no entry can name a Fino column under test"] = function()
        for _, name in {"fino", "fino-candidate", "fino-main", "fino-*"} do
            local entry: types.Expectation = {row = "tasks-1000000", runtime = name, status = "timeout", reason = "x"}
            test.equal(manifest.expectation_for({entry}, "tasks-1000000", BASELINE), nil)
            test.equal(manifest.expectation_for({entry}, "tasks-1000000", CANDIDATE), nil)
            support.contains(problem_of(entry :: any), "never excused")
        end
    end,

    ["a listed failure that did not happen is a problem"] = function()
        local cell, problem = judged("tasks-1000000", BASELINE, {status = "ok"})
        test.equal(cell.stale_expectation, "quadratic scheduler")
        test.equal(manifest.is_unexpected(cell), false)
        support.contains(problem, "did not happen")
        test.equal(select(2, judged("tasks-1000000", CANDIDATE, {status = "ok"})), nil) -- no entry applies to it
    end,

    ["manifest problems"] = function()
        local function with(changes: {[string]: any}): string
            local entry: {[string]: any} =
                {row = "http-*", runtime = "lune", status = "failed", match = "exit 1", reason = "why"}
            for key, value in changes do
                entry[key] = value
            end
            return problem_of(entry)
        end
        test.equal(with({}), "")
        test.equal(with({runtime = "baseline-fino"}), "")
        support.contains(with({intermittent = true}), "unknown keys: intermittent")
        support.contains(with({status = "flaky"}), "status must be")
        support.contains(problem_of({row = "http-*", runtime = "lune", reason = "why"}),
            "needs row, runtime, status and reason")
        support.contains(with({runtime = "elsewhere"}), "pinned runtime")
        support.contains(with({match = "("}), "not a regular expression")
    end,

    ["the shipped manifest is well formed and excuses one row of the baseline"] = function(ctx)
        local shipped: types.Manifest = support.read_json(ctx, "manifest.json")
        test.equal(#manifest.problems(shipped), 0)
        local baseline: {string} = {}
        for _, entry in assert(shipped.expected_failures) do
            if entry.runtime == manifest.BASELINE then
                table.insert(baseline, `{entry.row} {entry.status}`)
            end
            assert(not support.starts_with(entry.row, "json"), "a JSON failure is excused")
            -- An outcome that depends on the run cannot be listed.
            assert(not (entry.match or ""):find("socket", 1, true), "socket errors are excused")
        end
        test.equal(table.concat(baseline, ", "), "tasks-1000000 timeout")
        local pinned = assert(shipped.data["twitter.json"].safe_integers)
        test.equal(pinned.cut, 197)
        assert(pinned.sha256:find("^%x+$") and #pinned.sha256 == 64)
        assert(pinned.sha256 ~= shipped.data["twitter.json"].sha256)
    end,

    ["wildcards match as a shell does"] = function()
        local function matches(wildcard: string, name: string): boolean
            return name:find(manifest.wildcard_pattern(wildcard)) ~= nil
        end
        for _, case in {
            {"http-*", "http-json-8", true}, {"http-*", "xhttp-", false}, {"a?c", "abc", true}, {"a?c", "ac", false},
            {"row-[12]", "row-2", true}, {"row-[!12]", "row-2", false}, {"row-[!12]", "row-3", true},
            {"a.c", "abc", false}, {"a+%", "a+%", true}, {"[", "[", true}, {"tasks", "tasks-1", false},
        } :: {any} do
            test.equal(matches(case[1], case[2]), case[3])
        end
    end,
}
