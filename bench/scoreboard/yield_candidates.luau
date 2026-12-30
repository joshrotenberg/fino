--!strict
-- Measure every yield a tasks program offers, to choose the one the scoreboard
-- uses.
--
--     fino bench/scoreboard/yield_candidates.luau --fino main=target/release/fino
--
-- The tasks rows give each runtime the fastest yield that lets other tasks and
-- due timers run. This script is how that is decided, and how to dispute it.
-- For each runtime it takes every candidate listed in
-- programs/tasks/yields.json through the same steps:
--
-- 1. Three traced tasks must run their steps a1 a2 a3 b1 b2 b3 c1 c2 c3: each
--    of a task's two yields let both other tasks run.
-- 2. One task sets a 5 ms timer and then only yields for 0.2 s. The timer must
--    fire during that loop. A yield that keeps the timer waiting until the
--    yields stop does not go through the whole scheduler.
-- 3. A candidate that fails either probe does not qualify. It is still timed
--    where it runs, and printed with the reason.
-- 4. The candidates are timed in turn at 16,000 and at 1,000,000 tasks. A
--    candidate is judged by its best time over the launches, which other load
--    on the machine disturbs least; the median is printed with it.
-- 5. Among the qualifying candidates, those within 5% of the lowest best time
--    at 16,000 tasks are level there. Of these the one with the lowest best
--    time at 1,000,000 tasks is the fastest, and the ones within 5% of it at
--    that size are level with it. The first of the level candidates in the
--    order yields.json lists them is the winner; the list starts with the
--    yield the runtime documents for the purpose.
--
-- A size at which the candidates have fewer than three launches separates
-- nobody: one launch on a shared machine does not show 5%. At such a size the
-- candidates that finished are level, and ahead of those that did not.
--
-- The script prints the table that README.md records and exits 1 when a
-- runtime's `chosen` entry does not qualify, or is more than 5% behind the
-- winner at a size where both have three launches. `--counts` sets other
-- sizes, for a runtime that is slow at the default ones. `--record` writes
-- what was measured into yields.json, with the winner as `chosen`.
local command = require("./lib/command")
local fetch = require("./lib/fetch")
local fs = require("@fino/fs")
local guard = require("./lib/guard")
local io = require("@fino/io")
local json = require("./lib/ordered-json")
local launch = require("./lib/launch")
local measure = require("./lib/measure")
local rows = require("./lib/rows")
local runtimes = require("./lib/runtimes")
local system = require("./lib/system")
local task = require("@fino/task")
local text = require("./lib/text")
local types = require("./lib/types")
local yields = require("./lib/yields")

local HERE = debug.info(1, "s"):match("^(.*)/") or "."
local YIELDS = `{HERE}/programs/tasks/yields.json`

type Times = {[string]: yields.Times}

type Plan = {
    launcher: launch.Launcher, stage: string, small: number, large: number, runs: number, large_runs: number, timeout: number,
}

-- What one runtime's candidates did, by name.
type Tried = {
    names: {string},
    verdicts: {[string]: yields.Verdict},
    small: Times,
    large: Times,
    winner: string?,
}

local function seconds(value: number?): string
    if value == nil then
        return ""
    end
    return if value < 1 then string.format("%.1f ms", value * 1000) else string.format("%.2f s", value)
end

-- Time the candidates in turn, `runs` launches each. A candidate that fails or
-- times out is not run again and has no time.
local function time_candidates(plan: Plan, runtime: types.Runtime, script: string, names: {string}, count: number,
    runs: number): Times
    local samples: {[string]: {number}} = {}
    local stopped: {[string]: string} = {}
    for _, name in names do
        samples[name] = {}
    end
    for run = 0, runs - 1 do
        for _, name in measure.rotated(names, run) do
            if stopped[name] ~= nil then
                continue
            end
            local outcome = runtimes.run(plan.launcher, runtime, script, {count, name}, plan.timeout, plan.stage)
            local time = tonumber(outcome.values.seconds or "")
            if outcome.status == "ok" and outcome.values.done == tostring(count) and time ~= nil then
                table.insert(samples[name], time)
            else
                stopped[name] = if outcome.status == "timeout" then "timeout" else "fails"
                samples[name] = {}
            end
        end
    end
    local times: Times = {}
    for name, values in samples do
        local result: yields.Times = {n = #values, problem = stopped[name] or ""}
        if #values > 0 then
            result.median = rows.median(values)
            result.low = math.min(table.unpack(values))
            result.high = math.max(table.unpack(values))
        end
        times[name] = result
    end
    return times
end

local function try_candidates(plan: Plan, runtime: types.Runtime, script: string, names: {string}): Tried
    local verdicts: {[string]: yields.Verdict} = {}
    local runnable: {string} = {}
    for _, name in names do
        verdicts[name] = yields.probe(plan.launcher, runtime, script, name, plan.stage)
        if verdicts[name].trace == nil then
            table.insert(runnable, name)
        end
    end
    local small = time_candidates(plan, runtime, script, runnable, plan.small, plan.runs)
    local large = time_candidates(plan, runtime, script, runnable, plan.large, plan.large_runs)
    local pairs_by_name: {[string]: yields.Pair} = {}
    for _, name in runnable do
        if verdicts[name].timer == nil then
            pairs_by_name[name] = {
                small = yields.standing(small[name].low, small[name].n),
                large = yields.standing(large[name].low, large[name].n),
            }
        end
    end
    return {
        names = names, verdicts = verdicts, small = small, large = large, winner = yields.fastest(names, pairs_by_name),
    }
end

local function time_cell(result: yields.Times?): string
    if result == nil then
        return ""
    elseif result.median == nil then
        return if result.problem ~= "" then result.problem else "not run"
    elseif result.n == 1 then
        return `{seconds(result.median)} (1 run)`
    end
    return `{seconds(result.low)} ({seconds(result.median)})`
end

local function table_line(title: string, name: string, code: string, tried: Tried, chosen: boolean): string
    local verdict = tried.verdicts[name]
    local excluded = verdict.trace or verdict.timer
    local said = if chosen then "**chosen**" else "qualifies"
    if excluded ~= nil then
        said = `excluded: {excluded}{if chosen then ", but **chosen**" else ""}`
    end
    local timer = if verdict.trace then "" elseif verdict.timer then "no" else "yes"
    return `| {title} | \`{code}\` | {if verdict.trace then "no" else "yes"} | {timer} |`
        .. ` {if verdict.lone then text.duration(verdict.lone) else ""} | {time_cell(tried.small[name])} |`
        .. ` {time_cell(tried.large[name])} | {said} |`
end

-- A candidate's record in yields.json.
local function record_of(plan: Plan, tried: Tried, name: string, code: string): yields.Candidate
    local verdict = tried.verdicts[name]
    local record: yields.Candidate = {
        code = code, interleaves = verdict.trace == nil, excluded = verdict.trace or verdict.timer,
    }
    if verdict.trace == nil then
        local best: {[string]: number}, launches: {[string]: number} = {}, {}
        local order: {string} = {}
        for _, size in {{count = plan.small, times = tried.small}, {count = plan.large, times = tried.large}} do
            local result = size.times[name]
            local count = string.format("%d", size.count)
            if result.low ~= nil then
                best[count], launches[count] = result.low, result.n
                table.insert(order, count)
            end
        end
        record.timer_fires = verdict.timer == nil
        record.lone_yield_seconds = verdict.lone
        record.best_seconds = json.ordered(best, order)
        record.launches = json.ordered(launches, order)
    end
    return json.ordered(record, {
        "code", "interleaves", "timer_fires", if verdict.trace == nil then "lone_yield_seconds?" else "lone_yield_seconds",
        "best_seconds", "launches", "excluded",
    })
end

-- Why the chosen yield is not the right one, or nil.
local function choice_problem(tried: Tried, chosen: string): string?
    local winner = tried.winner
    local verdict = tried.verdicts[chosen]
    if winner == nil or verdict.trace ~= nil or verdict.timer ~= nil or tried.small[chosen].low == nil then
        return `\`{chosen}\` is chosen, but it does not qualify`
    elseif chosen ~= winner and (yields.beaten(tried.small[chosen], tried.small[winner])
        or yields.beaten(tried.large[chosen], tried.large[winner])) then
        return `\`{chosen}\` is chosen, but \`{winner}\` is faster`
    end
    return nil
end

local function measure_candidates(ctx: system.Context, scope: task.Scope, given: {[string]: any}): number
    local function log(message: string)
        launch.log(ctx, message)
    end
    local counts: {number} = given.counts or {16_000, 1_000_000}
    local watchman = guard.start(ctx, scope)
    local cache: fetch.Cache = {
        ctx = ctx, directory = system.absolute(ctx, given.cache or `{HERE}/.cache`), offline = given.offline == true,
        log = log, protect = watchman.protect,
    }
    local manifest: types.Manifest? = command.read_input(ctx, `{HERE}/manifest.json`)
    local entries: {[string]: yields.Entry}? = command.read_input(ctx, YIELDS)
    if manifest == nil or entries == nil then
        return 2
    end
    local present, described = runtimes.resolve(cache, manifest, {fino = given.fino or {}, runtimes = given.runtimes})
    local work = fs.temp_dir(ctx, scope, nil)
    watchman.protect(work)
    local plan: Plan = {
        launcher = {ctx = ctx, scrub = {`{work}/`, `{HERE}/`}, guard = watchman},
        stage = runtimes.stage_programs(ctx, `{HERE}/programs`, work, described),
        small = counts[1], large = counts[2], runs = given.runs or 7, large_runs = given.large_runs or 3,
        timeout = given.timeout or 120,
    }
    local wrong: {string} = runtimes.missing(described)
    local recorded: {[string]: boolean} = {}
    local lines = {
        "| Runtime | Yield | Other tasks run | Due timer runs | A lone yield takes |"
            .. ` {text.grouped(plan.small)} tasks: best (median) | {text.grouped(plan.large)} tasks: best (median) |`
            .. " Verdict |",
        "| --- | --- | --- | --- | --- | --- | --- | --- |",
    }
    for _, runtime in present do
        local key = yields.key_of(runtime)
        local entry = entries[key]
        local script = runtimes.find_program(ctx, runtime, plan.stage, "tasks")
        if script == nil or entry == nil then
            continue
        end
        local names = json.keys(entry.candidates)
        log(`{runtime.id}: {table.concat(names, ", ")}`)
        local tried = try_candidates(plan, runtime, script, names)
        local record = given.record == true and not recorded[key]
        if record and tried.winner ~= nil then
            entry.chosen = tried.winner -- nobody picks by hand: the record and the choice are one measurement
        end
        local title = if runtime.role == "fino" then `Fino ({runtime.version})` else runtime.name
        for _, name in names do
            local code = entry.candidates[name].code
            table.insert(lines, table_line(title, name, code, tried, name == entry.chosen))
            if record then
                entry.candidates[name] = record_of(plan, tried, name, code)
            end
        end
        recorded[key] = true
        local problem = choice_problem(tried, entry.chosen)
        if problem ~= nil then
            table.insert(wrong, `{runtime.id}: {problem}`)
        end
    end
    io.write_line(ctx, table.concat(lines, "\n"))
    if given.record then
        system.check_interrupt(ctx)
        fs.write(ctx, YIELDS, json.encode(entries, 2) .. "\n")
        log(`recorded in {YIELDS}`)
    end
    for _, problem in wrong do
        log(problem)
    end
    return if #wrong > 0 then 1 else 0
end

local YIELD_CANDIDATES: command.Command = {
    usage = "fino bench/scoreboard/yield_candidates.luau [--fino LABEL=PATH]... [options]",
    about = "Measure every yield a tasks program offers, to choose the one the scoreboard uses.",
    options = {
        {name = "fino", kind = "label", many = true, value = "LABEL=PATH"},
        {name = "cache", kind = "text", value = "CACHE"},
        {name = "runtimes", kind = "list", value = "IDS", help = "comma-separated pinned runtimes (default: all)"},
        {name = "offline", kind = "flag"},
        {name = "counts", kind = "integers", value = "SMALL,LARGE",
            help = "the two numbers of tasks (default: 16000,1000000)"},
        {name = "runs", kind = "integer", help = "launches per candidate at the small size (default: 7)"},
        {name = "large-runs", kind = "integer", help = "launches per candidate at the large size (default: 3)"},
        {name = "timeout", kind = "number", value = "SECONDS"},
        {name = "record", kind = "flag", help = "write the probes, the best times and the winner as `chosen` into"
            .. " yields.json (for Fino: those of the first --fino)"},
    },
    operands = 0,
    run = function(ctx, parsed)
        local status = 1
        task.scope(ctx, function(scope)
            status = measure_candidates(ctx, scope, parsed.values)
            scope.cancel()
        end)
        return status
    end,
}

return {command = YIELD_CANDIDATES, main = command.main_of(YIELD_CANDIDATES)}
