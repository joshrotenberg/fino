--!strict
-- The Luau benchmark suite: the mean, and what may leave a program out of it.
local json = require("../lib/ordered-json")
local manifest = require("../lib/manifest")
local rows = require("../lib/rows")
local suite = require("../lib/suite")
local support = require("./support")
local test = require("@fino/test")
local types = require("../lib/types")

local near, contains = support.near, support.contains
local A, B, C = "bench/tests/a.lua", "bench/tests/b.lua", "bench/tests/c.lua"
local PROGRAMS = {A, B, C}

type Failures = {[string]: {[string]: types.SuiteFailure}}

local function failed(reason: string): types.SuiteFailure
    return {status = "failed", reason = reason}
end

local function timed_out(reason: string): types.SuiteFailure
    return {status = "timeout", reason = reason}
end

-- Three launches of one benchmark per program, with these seconds; a failure
-- takes the place of the samples.
local function measured(seconds: {[string]: {number}}, failures: Failures?): suite.Measured
    local given: Failures = failures or {}
    local result: suite.Measured = {samples = {}, failures = given}
    for index, program in PROGRAMS do
        result.samples[program] = {}
        for id, values in seconds do
            if (given[program] or {})[id] == nil then
                result.samples[program][id] = {run = {values[index], values[index], values[index]}}
            end
        end
    end
    return result
end

local IDS = {"fino-main", "lune", "luau"}

local function three(a: number, b: number, c: number): {[string]: {number}}
    return {["fino-main"] = {a, b, c}, lune = {1, 1, 1}, luau = {2, 2, 2}}
end

local function summary(found: suite.Measured, not_compared: {[string]: boolean}?): suite.Summary
    return suite.summarize(IDS, "luau", PROGRAMS, found, not_compared or {})
end

-- The rules: three programs. Lune takes 1 s on each and the reference 2 s.
-- Fino takes 1 s on the first two and 250 s on the third, which puts it 6.3
-- times behind Lune on the mean over all three and level with it without the
-- third.
local MAIN, CANDIDATE = support.column("fino-main", "fino", true), support.column("fino-candidate", "fino")
local LUNE, ZUNE, LUAU = support.column("lune"), support.column("zune"), support.column("luau", "reference")
local SECONDS = {
    ["fino-candidate"] = {1, 1, 250}, ["fino-main"] = {1, 1, 250}, lune = {1, 1, 1}, zune = {1.5, 1.5, 1.5},
    luau = {2, 2, 2},
}

local function entry(runtime: string, status: string?, match: string?, program: string?): types.Expectation
    return {
        row = `luau-bench:{program or C}`, runtime = runtime, status = status or "failed", match = match or "no getfenv",
        reason = `{runtime} cannot run it`,
    }
end

local function judged(entries: {types.Expectation}, failures: Failures?, columns: {types.Runtime}?): (suite.Report, types.Row)
    local present = columns or {CANDIDATE, LUNE, LUAU}
    local seconds: {[string]: {number}} = {}
    for _, column in present do
        seconds[column.id] = SECONDS[column.id]
    end
    local report = suite.report(entries, present, PROGRAMS, measured(seconds, failures))
    local row = rows.new("vm-luau-bench", "vm", "Luau benchmark suite", "s", "lower")
    for _, column in present do
        rows.decide(row, column.id, report.cells[column.id])
    end
    return report, rows.finish(row, present, entries, 4)
end

local function problem(row: types.Row, column: types.Runtime): string?
    return manifest.cell_problem(row.cells[column.id] :: any, column.role)
end

return {
    ["the mean is the geometric mean over the same set"] = function()
        local result = summary(measured(three(1, 2, 4)))
        test.equal(result.compared, PROGRAMS)
        test.equal(result.benchmarks_in_mean, 3)
        near(result.cells["fino-main"].median, 2)
        near(result.cells.lune.median, 1)
        test.equal(result.cells["fino-main"].programs_missed, 0)
        near(summary(measured(three(0.25, 4, 8))).cells["fino-main"].median, 2)
    end,

    -- The reported defect: 400 times slower on one of three programs put Fino
    -- well behind; letting that program time out put Fino first.
    ["a timeout on a slow program removes the mean instead of improving it"] = function()
        local slow = summary(measured(three(0.5, 0.5, 400)))
        assert(assert(slow.cells["fino-main"].median) > 4 * assert(slow.cells.lune.median))
        local late = summary(measured(three(0.5, 0.5, 400),
            {[C] = {["fino-main"] = timed_out("no result within 300 s")}}))
        local cell = late.cells["fino-main"]
        test.equal(cell.status, "timeout")
        test.equal(cell.median, nil)
        test.equal(cell.programs_missed, 1)
        test.equal(cell.programs_compared, 3)
        contains(cell.reason, C)
        -- The others are still measured over all three programs.
        test.equal(late.benchmarks_in_mean, 3)
        test.equal(late.cells.lune, slow.cells.lune)
        local row: types.Row = {
            id = "", group = "", title = "", unit = "s", better = "lower", detail = "", cells = late.cells, leaders = {},
        }
        rows.rank(row, {MAIN, LUNE, LUAU})
        test.equal(row.leaders, {"lune"})
        test.equal(manifest.is_unexpected(cell :: any), true)
    end,

    ["a failure removes the mean"] = function()
        local result = summary(measured(three(0.5, 0.5, 0.5),
            {[A] = {["fino-main"] = failed("exit 1")}, [B] = {["fino-main"] = timed_out("slow")}}))
        test.equal(result.cells["fino-main"].status, "failed")
        contains(result.cells["fino-main"].reason,
            "did not complete 2 of the 3 compared programs (1 timed out, 1 failed)")
        test.equal(result.cells.lune.status, "ok")
    end,

    ["a program the reference fails is not standalone"] = function()
        local everyone = {["fino-main"] = failed("x"), lune = failed("x"), luau = failed("needs a harness")}
        local result = summary(measured(three(1, 1, 1), {[B] = everyone}))
        test.equal(result.not_standalone, {[B] = "needs a harness"})
        test.equal(result.benchmarks_in_mean, 2)
        test.equal(result.cells["fino-main"].status, "ok")
    end,

    ["a timeout of the reference does not drop the program"] = function()
        local result = summary(measured(three(1, 1, 1), {[B] = {luau = timed_out("busy machine")}}))
        test.equal(result.not_standalone, {})
        test.equal(result.cells.luau.status, "timeout")
        test.equal(result.cells["fino-main"].status, "ok")
        test.equal(result.benchmarks_in_mean, 3)
    end,

    ["a program left out is left out for everyone"] = function()
        local result = summary(measured(three(1, 1, 400), {[C] = {lune = failed("no getfenv")}}), {[C] = true})
        test.equal(result.not_compared, {C})
        test.equal(result.benchmarks_in_mean, 2)
        test.equal(result.cells.lune.status, "ok") -- the listed failure does not cost the mean
        near(result.cells["fino-main"].median, 1)
        test.equal(result.cells.lune.programs_failed, 1)
        assert(result.failed.lune[C] ~= nil)
    end,

    ["a program that never ran is a failure"] = function()
        local found = measured(three(1, 1, 1))
        found.samples[A]["fino-main"] = nil :: any
        local result = summary(found)
        test.equal(result.cells["fino-main"].status, "failed")
        test.equal(result.failed["fino-main"][A].reason, "was not run")
        test.equal(result.cells.lune.status, "ok")
    end,

    ["different benchmark names are a failure"] = function()
        local found = measured(three(1, 1, 1))
        found.samples[A]["fino-main"] = {other = {0.001, 0.001, 0.001}}
        local result = summary(found)
        test.equal(result.cells["fino-main"].status, "failed")
        test.equal(result.benchmarks_in_mean, 3)
    end,

    ["without the reference, only what every runtime fails is dropped"] = function()
        local ids = {"fino-main", "lune"}
        local seconds = {["fino-main"] = {1, 1, 1}, lune = {1, 1, 1}}
        local everyone = {[B] = {["fino-main"] = failed("x"), lune = failed("x")}}
        local result = suite.summarize(ids, nil, PROGRAMS, measured(seconds, everyone), {})
        test.equal(json.keys(result.not_standalone), {B})
        test.equal(result.cells["fino-main"].status, "ok")
        local one_late = {[B] = {["fino-main"] = timed_out("x"), lune = failed("x")}}
        result = suite.summarize(ids, nil, PROGRAMS, measured(seconds, one_late), {})
        test.equal(result.not_standalone, {})
        test.equal(result.cells["fino-main"].status, "timeout")
        test.equal(result.cells.lune.status, "failed")
    end,

    ["nothing to compare"] = function()
        local result = suite.summarize(IDS, "luau", {}, {samples = {}, failures = {}}, {})
        for _, id in IDS do
            test.equal(result.cells[id].status, "skipped")
        end
    end,

    ["Fino is behind on the whole suite"] = function()
        local report, row = judged({})
        test.equal(#report.problems, 0)
        test.equal(row.leaders, {"lune"})
        near(row.cells["fino-candidate"].vs_first, 250 ^ (1 / 3))
        test.equal(#report.summary.compared, 3)
        test.equal(#report.summary.not_compared, 0)
    end,

    -- In every spelling: the slow program stays compared, a slow Fino stays
    -- behind, and a Fino that times out is a problem.
    ["an entry for Fino removes nothing and excuses nothing"] = function()
        for _, who in {"fino", "fino-candidate", "baseline-fino"} do
            local entries = {entry(who, "timeout", "no result")}
            local report, row = judged(entries)
            test.equal(#report.summary.compared, 3)
            test.equal(row.leaders, {"lune"})
            assert(assert(row.cells["fino-candidate"].vs_first) > 6.2)

            report, row = judged(entries, {[C] = {["fino-candidate"] = timed_out("no result within 300 s")}})
            local cell = row.cells["fino-candidate"]
            test.equal(#report.summary.compared, 3)
            test.equal(cell.status, "timeout")
            test.equal(cell.programs_missed, 1)
            test.equal(cell.median, nil)
            test.equal(cell.expected, nil)
            test.equal(row.leaders, {"lune"})
            assert(problem(row, CANDIDATE) ~= nil)
        end
    end,

    ["a hard failure of Fino is never a reason to drop a program"] = function()
        local report, row = judged({entry("baseline-fino")}, {[C] = {["fino-main"] = failed("no getfenv here")}},
            {MAIN, LUNE, LUAU})
        local cell = row.cells["fino-main"]
        test.equal(#report.summary.compared, 3)
        test.equal(cell.status, "failed") -- no mean, not ranked, but known, for the baseline only
        test.equal(cell.median, nil)
        test.equal(cell.expected, "baseline-fino cannot run it")
        test.equal(problem(row, MAIN), nil)
        test.equal(row.leaders, {"lune"})
    end,

    ["the baseline entry does not cover a candidate"] = function()
        local _, row = judged({entry("baseline-fino")}, {[C] = {["fino-candidate"] = failed("no getfenv here")}})
        test.equal(row.cells["fino-candidate"].expected, nil)
        contains(problem(row, CANDIDATE), "failed:")
    end,

    ["a rival's listed hard failure removes the program for everyone"] = function()
        local report, row = judged({entry("lune")}, {[C] = {lune = failed("c.luau:7: no getfenv")}})
        test.equal(#report.problems, 0)
        test.equal(#report.summary.compared, 2)
        test.equal(report.removed, {[C] = {{runtime = "lune", known = "lune cannot run it", reason = "c.luau:7: no getfenv"}}})
        test.equal(row.cells.lune.status, "ok")
        near(row.cells["fino-candidate"].vs_first, 1)
        test.equal(report.summary.failed.lune[C].expected, "lune cannot run it")
    end,

    ["Fino failing a removed program is still a problem"] = function()
        local report, row = judged({entry("lune")},
            {[C] = {lune = failed("c.luau:7: no getfenv"), ["fino-candidate"] = failed("bit32 is nil")}})
        test.equal(report.problems, {`luau-bench:{C} / fino-candidate: failed: bit32 is nil`})
        test.equal(row.cells["fino-candidate"].status, "ok") -- ranked on the two compared programs
    end,

    ["a timeout never removes a program"] = function()
        for _, case in {
            {entries = {entry("lune", "timeout", "no result")}, known = true}, -- listed as a timeout
            {entries = {entry("lune")}, known = false}, -- listed as a hard failure: not what happened
            {entries = {} :: {types.Expectation}, known = false},
        } do
            local report, row = judged(case.entries, {[C] = {lune = timed_out("no result within 300 s")}},
                {CANDIDATE, LUNE, ZUNE, LUAU})
            local cell = row.cells.lune
            test.equal(#report.summary.compared, 3)
            test.equal(cell.status, "timeout")
            test.equal(cell.programs_missed, 1)
            test.equal(cell.expected ~= nil, case.known)
            test.equal(problem(row, LUNE) == nil, case.known)
            test.equal(row.leaders, {"zune"})
            assert(assert(row.cells["fino-candidate"].vs_first) > 4) -- still behind, on all three
        end
    end,

    ["a failure with another message removes nothing"] = function()
        local report, row = judged({entry("lune")}, {[C] = {lune = failed("segmentation fault")}})
        test.equal(#report.summary.compared, 3)
        test.equal(row.cells.lune.status, "failed")
        assert(problem(row, LUNE) ~= nil)
        test.equal(row.leaders, {"fino-candidate"}) -- the only contender with a mean; Lune is red
    end,

    ["a stale entry is a problem and removes nothing"] = function()
        local report, row = judged({entry("lune")}) -- listed, but Lune completes the program
        test.equal(#report.summary.compared, 3)
        assert(assert(row.cells["fino-candidate"].vs_first) > 6.2)
        test.equal(#report.problems, 1)
        contains(report.problems[1], `luau-bench:{C} / lune: manifest.json lists a known failure here`)
        contains(report.problems[1], "did not happen")
    end,

    ["an entry for a program that was not run is ignored"] = function()
        test.equal(#judged({entry("lune", nil, nil, "bench/tests/elsewhere.lua")}).problems, 0)
    end,

    ["the removed programs depend only on what happened"] = function()
        local entries = {entry("lune"), entry("baseline-fino")}
        local failures = {[C] = {lune = failed("no getfenv"), ["fino-main"] = failed("no getfenv")}}
        local removed = suite.removed_programs(entries, {MAIN, LUNE}, PROGRAMS, failures)
        test.equal(#removed[C], 1)
        test.equal(removed[C][1].runtime, "lune")
        test.equal(suite.removed_programs(entries, {MAIN}, PROGRAMS, failures), {})
        test.equal(suite.removed_programs(entries, {MAIN, LUNE}, PROGRAMS, {}), {})
    end,

    ["upstream's import is replaced in each of its forms"] = function()
        local parent = "local bench = script and require(script.Parent.bench_support)"
        for _, form in {
            parent, parent .. ' or prequire("bench_support")', parent .. ' or require("../bench_support")',
            parent .. ' or prequire("bench_support") or require("../../bench_support")',
        } do
            local source, count = suite.replace_import(`-- a\n{form}\nreturn 1`, "./support")
            test.equal(source, '-- a\nlocal bench = require("./support")\nreturn 1')
            test.equal(count, 1)
        end
        test.equal(select(2, suite.replace_import("return 1", "./support")), 0)
    end,

    ["the times of a launch are read from its output"] = function()
        local found: suite.Measured = {samples = {[A] = {}}, failures = {}}
        test.equal(suite.add_samples(found, A, "lune", "x\n|><|one|><|1.5|><|2||_||\n|><|two|><|4||_||\n"), true)
        test.equal(suite.add_samples(found, A, "lune", "|><|one|><|3||_||"), true)
        test.equal(found.samples[A].lune, {one = {0.0015, 0.002, 0.003}, two = {0.004}})
        test.equal(suite.add_samples(found, A, "zune", "nothing"), false)
    end,
}
