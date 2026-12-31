--!strict
-- The Luau benchmark suite: which programs are compared, which runtimes get a
-- mean, and what is a problem. README.md, "The Luau benchmark suite", has the
-- rules.
local json = require("./ordered-json")
local manifest = require("./manifest")
local rows = require("./rows")
local text = require("./text")
local types = require("./types")

local PREFIX = "luau-bench:" -- marks a suite program in an expected-failure entry
local TAG = "0.748"

type Samples = {[string]: {number}} -- seconds by benchmark name

-- What the launches gave, by program and then by runtime: the samples of a
-- runtime that completed the program, and the failure of one that did not.
export type Measured = {
    samples: {[string]: {[string]: Samples}},
    failures: {[string]: {[string]: types.SuiteFailure}},
}

export type Removed = {[string]: {types.SuiteCause}}

export type Summary = {
    reference: string?,
    standalone: {string},
    not_standalone: {[string]: string},
    compared: {string},
    not_compared: {string},
    benchmarks: {types.SuiteBenchmark},
    benchmarks_in_mean: number,
    failed: {[string]: {[string]: types.SuiteFailure}}, -- by runtime, then by program
    cells: {[string]: types.Cell},
}

export type Report = {
    summary: Summary, removed: Removed, cells: {[string]: types.Cell}, problems: {string}, runtimes: {string},
}

-- Replace upstream's import of bench_support, which is one of
--
--     local bench = script and require(script.Parent.bench_support)
--     ... or prequire("bench_support")
--     ... or require("../bench_support")
--
-- in this order, each of the last two optional, with a plain `require`.
-- Returns the new source and how many imports there were.
local IMPORT = "local bench = script and require%(script%.Parent%.bench_support%)"

local function replace_import(source: string, module: string): (string, number)
    local parts: {string} = {}
    local count, at = 0, 1
    while true do
        local start, stop = source:find(IMPORT, at)
        if start == nil or stop == nil then
            table.insert(parts, source:sub(at))
            return table.concat(parts), count
        end
        local _, optional = source:find('^%s*or prequire%("bench_support"%)', stop + 1)
        stop = optional or stop
        local _, relative, dots = source:find('^%s*or require%("([./]+)bench_support"%)', stop + 1)
        if relative ~= nil and (dots :: string):gsub("%.%./", "") == "" then
            stop = relative
        end
        table.insert(parts, source:sub(at, start - 1))
        table.insert(parts, `local bench = require("{module}")`)
        count += 1
        at = stop + 1
    end
end

-- Add the times one launch printed, as `|><|name|><|ms|><|ms...||_||` lines.
-- False when the output has none.
local function add_samples(measured: Measured, program: string, runtime: string, output: string): boolean
    local own = measured.samples[program][runtime] or {}
    local found = false
    for name, times in output:gmatch("|><|([^\n]-)(|><|[-+%d.e|><]+)||_||") do
        for time in (times or ""):gmatch("[^|><]+") do
            local milliseconds = tonumber(time)
            if milliseconds == nil then
                return false
            end
            own[name] = own[name] or {}
            table.insert(own[name], milliseconds / 1000)
        end
        found = true
    end
    measured.samples[program][runtime] = own
    return found
end

-- The programs left out of the mean, each with the runtimes that cause it.
--
-- A program is left out, for every runtime alike, only when a pinned runtime
-- failed it in this run with the failure the manifest lists for that runtime:
-- a `failed` entry whose `match` is found in the reason. That is a program the
-- rival cannot run at all, and comparing the others on it would say nothing
-- about the rival.
--
-- Nothing else removes a program. A timeout does not, listed or not: the
-- runtime that timed out simply has no mean. A Fino column never does,
-- whatever the manifest says about the baseline. A listed failure that did not
-- happen does not either; `report` calls that entry stale.
local function removed_programs(known: {types.Expectation}, runtimes: {types.Runtime}, programs: {string},
    failures: {[string]: {[string]: types.SuiteFailure}}): Removed
    local removed: Removed = {}
    for _, program in programs do
        for _, runtime in runtimes do
            local failure = (failures[program] or {})[runtime.id]
            if runtime.role == "fino" or failure == nil or failure.status ~= "failed" then
                continue
            end
            local entry = manifest.expectation_for(known, PREFIX .. program, runtime)
            if entry ~= nil and manifest.matches(entry, failure.status, failure.reason) then
                removed[program] = removed[program] or {}
                table.insert(removed[program], {runtime = runtime.id, known = entry.reason, reason = failure.reason})
            end
        end
    end
    return removed
end

local function sorted_names(object: {[string]: any}): {string}
    local names: {string} = {}
    for name in object do
        table.insert(names, name)
    end
    table.sort(names)
    return names
end

-- Why a program does not run standalone, or nil. That is the case when the
-- stock `luau` CLI fails it. A timeout of the reference is not evidence that
-- the program needs a harness, so such a program stays in and the reference
-- has a timeout. Without the reference, a program is dropped only when every
-- runtime failed it and none merely timed out.
local function not_standalone_reason(ids: {string}, reference: string?,
    failures: {[string]: types.SuiteFailure}): string?
    if reference ~= nil then
        local failure = failures[reference]
        return if failure ~= nil and failure.status == "failed" then failure.reason else nil
    end
    for _, id in ids do
        if failures[id] == nil or failures[id].status ~= "failed" then
            return nil
        end
    end
    return if #ids > 0 then "every runtime failed it" else nil
end

-- The runtimes that completed a program with the same benchmarks as the
-- reference, the names of those benchmarks, and a failure for each other one.
local function completed(ids: {string}, reference: string?, samples: {[string]: Samples},
    failures: {[string]: types.SuiteFailure}): ({[string]: Samples}, {string}, {[string]: types.SuiteFailure})
    local done: {[string]: Samples} = {}
    local failed: {[string]: types.SuiteFailure} = {}
    local every: Samples = {}
    for _, id in ids do
        if failures[id] ~= nil then
            failed[id] = table.clone(failures[id])
        elseif samples[id] ~= nil then
            done[id] = samples[id]
            for name, times in samples[id] do
                every[name] = times
            end
        else
            failed[id] = {status = "failed", reason = "was not run"}
        end
    end
    local names = sorted_names(if reference ~= nil and done[reference] ~= nil then done[reference] else every)
    for _, id in ids do
        if done[id] ~= nil and table.concat(sorted_names(done[id]), "\n") ~= table.concat(names, "\n") then
            failed[id] = {status = "failed", reason = "reported a different set of benchmarks"}
            done[id] = nil
        end
    end
    return done, names, failed
end

-- The cell of a runtime that missed compared programs.
local function missed_cell(missed: {string}, compared: number, failed: {[string]: types.SuiteFailure}): types.Cell
    local timeouts = 0
    for _, program in missed do
        timeouts += if failed[program].status == "timeout" then 1 else 0
    end
    local parts: {string} = {}
    if timeouts > 0 then
        table.insert(parts, `{timeouts} timed out`)
    end
    if #missed > timeouts then
        table.insert(parts, `{#missed - timeouts} failed`)
    end
    local listed = table.concat(missed, ", ", 1, math.min(#missed, 5)) .. (if #missed > 5 then " ..." else "")
    return {
        status = if timeouts == #missed then "timeout" else "failed",
        reason = `did not complete {#missed} of the {compared} compared programs ({table.concat(parts, ", ")}),`
            .. ` so it has no mean: {listed}`,
    }
end

-- The geometric mean of a runtime's benchmarks, for each summary value.
local function mean_cell(id: string, benchmarks: {types.SuiteBenchmark}): types.Cell
    local n = math.huge
    for _, benchmark in benchmarks do
        n = math.min(n, benchmark.cells[id].n)
    end
    local function geomean(key: string): number
        local sum = 0
        for _, benchmark in benchmarks do
            sum += math.log(math.max((benchmark.cells[id] :: any)[key], 1e-9))
        end
        return math.exp(sum / #benchmarks)
    end
    return {
        status = "ok", n = n, median = geomean("median"), low = geomean("low"), high = geomean("high"),
        min = geomean("min"), max = geomean("max"),
    }
end

local function cell_of(id: string, missed: {string}, compared: number, failed: {[string]: types.SuiteFailure},
    in_mean: {types.SuiteBenchmark}): types.Cell
    if #missed > 0 then
        return missed_cell(missed, compared, failed)
    elseif #in_mean == 0 then
        return {status = "skipped", reason = "no program to compare"}
    end
    return mean_cell(id, in_mean)
end

-- Turn the samples into the suite cells and the per-benchmark table.
--
-- `not_compared` holds the standalone programs that `removed_programs` takes
-- out. They are run and reported, and left out of the mean for every runtime
-- alike.
--
-- A runtime is ranked only if it completed every compared program, with the
-- same benchmarks as the reference. Its cell is then the geometric mean of its
-- per-benchmark medians over all compared benchmarks, so every ranked column
-- is a mean over the same set. A runtime that failed or timed out on any
-- compared program gets no mean: its cell says how many programs it did not
-- complete. Failing can therefore never improve a column's place.
local function summarize(ids: {string}, reference: string?, programs: {string}, measured: Measured,
    not_compared: {[string]: any}): Summary
    local summary: Summary = {
        reference = reference, standalone = {}, not_standalone = {}, compared = {}, not_compared = {}, benchmarks = {},
        benchmarks_in_mean = 0, failed = {}, cells = {},
    }
    local in_mean: {types.SuiteBenchmark} = {}
    for _, id in ids do
        summary.failed[id] = {}
    end
    for _, program in programs do
        local failures = measured.failures[program] or {}
        local reason = not_standalone_reason(ids, reference, failures)
        if reason ~= nil then
            summary.not_standalone[program] = reason
            continue
        end
        local is_compared = not_compared[program] == nil
        table.insert(summary.standalone, program)
        table.insert(if is_compared then summary.compared else summary.not_compared, program)
        local done, names, failed = completed(ids, reference, measured.samples[program] or {}, failures)
        for id, failure in failed do
            summary.failed[id][program] = failure
        end
        for _, name in names do
            local cells: {[string]: types.Spread} = {}
            for id, samples in done do
                cells[id] = rows.summarize(samples[name])
            end
            local benchmark = {program = program, name = name, compared = is_compared, cells = json.ordered(cells, ids)}
            table.insert(summary.benchmarks, benchmark)
            if is_compared then
                table.insert(in_mean, benchmark)
            end
        end
    end
    summary.benchmarks_in_mean = #in_mean

    for _, id in ids do
        local failed = summary.failed[id]
        local missed: {string} = {}
        for _, program in summary.compared do
            if failed[program] ~= nil then
                table.insert(missed, program)
            end
        end
        local cell = cell_of(id, missed, #summary.compared, failed, in_mean)
        cell.missed = missed
        cell.programs_compared = #summary.compared
        cell.programs_missed = #missed
        local incomplete = #sorted_names(failed)
        cell.programs_failed = incomplete
        cell.programs_passed = #summary.standalone - incomplete
        summary.cells[id] = cell
    end
    return summary
end

-- The reasons of the listed failures a runtime's missing mean comes from, when
-- every program it missed is one: then having no mean is known too.
local function known_reasons(missed: {string}, failed: {[string]: types.SuiteFailure}): string?
    local reasons: {[string]: boolean} = {}
    for _, program in missed do
        local expected = failed[program].expected
        if expected == nil then
            return nil
        end
        reasons[expected] = true
    end
    return if #missed > 0 then table.concat(sorted_names(reasons), "; ") else nil
end

-- Judge the suite: the cells of its row, and every failure the manifest does
-- not list as known and that no cell shows.
local function report(expectations: {types.Expectation}, runtimes: {types.Runtime}, programs: {string},
    measured: Measured): Report
    local known: {types.Expectation} = {}
    for _, entry in expectations do
        if text.starts_with(entry.row, PREFIX) then
            table.insert(known, entry)
        end
    end
    local ids: {string} = {}
    local reference: string? = nil
    for _, runtime in runtimes do
        table.insert(ids, runtime.id)
        reference = if runtime.id == "luau" then "luau" else reference
    end
    local removed = removed_programs(known, runtimes, programs, measured.failures)
    local summary = summarize(ids, reference, programs, measured, removed)
    local problems: {string} = {}
    local cells: {[string]: types.Cell} = {}
    for _, runtime in runtimes do
        local failed = summary.failed[runtime.id]
        for _, program in summary.standalone do
            local entry = manifest.expectation_for(known, PREFIX .. program, runtime)
            local failure = failed[program]
            local where = `{PREFIX}{program} / {runtime.id}`
            if failure ~= nil then
                manifest.judge(failure :: any, entry)
                -- A failure on a compared program is reported through the suite cell.
                if removed[program] ~= nil and manifest.is_unexpected(failure :: any) then
                    table.insert(problems, `{where}: {failure.status}: {failure.reason}`)
                end
            elseif entry ~= nil then
                table.insert(problems, `{where}: {manifest.stale_problem(entry.reason)}`)
            end
        end
        local cell = summary.cells[runtime.id]
        cell.expected = known_reasons(cell.missed or {}, failed)
        cell.missed = nil
        cells[runtime.id] = cell
    end
    return {summary = summary, removed = removed, cells = cells, problems = problems, runtimes = ids}
end

type Facts = {
    source: string, directories: {string}, held_back: number, programs: number, launches: number, inner_runs: number,
}

-- The `luau_bench` entry of results.json.
local function describe(found: Report, facts: Facts): types.Suite
    local summary = found.summary
    local not_compared: {{program: string, causes: {types.SuiteCause}}} = {}
    for _, program in summary.not_compared do
        table.insert(not_compared, {program = program, causes = found.removed[program]})
    end
    return json.ordered({
        tag = TAG, source = facts.source, directories = facts.directories, held_back_files = facts.held_back,
        programs_found = facts.programs, programs_standalone = #summary.standalone,
        programs_compared = #summary.compared, not_compared = json.array(not_compared), benchmarks = #summary.benchmarks,
        benchmarks_in_mean = summary.benchmarks_in_mean, launches = facts.launches, inner_runs = facts.inner_runs,
        reference = summary.reference, runtimes = json.array(found.runtimes), not_standalone = summary.not_standalone,
        failed = json.ordered(summary.failed, found.runtimes), results = json.array(summary.benchmarks),
    }, {
        "tag", "source", "directories", "held_back_files", "programs_found", "programs_standalone", "programs_compared",
        "not_compared", "benchmarks", "benchmarks_in_mean", "launches", "inner_runs", "reference?", "runtimes",
        "not_standalone", "failed", "results",
    })
end

return {
    PREFIX = PREFIX, replace_import = replace_import, add_samples = add_samples, removed_programs = removed_programs,
    summarize = summarize, report = report, describe = describe,
}
