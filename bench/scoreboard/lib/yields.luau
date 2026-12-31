--!strict
-- The yield a task uses in the tasks rows: the probes that decide whether a
-- yield qualifies, and the rule that chooses among those that do.
local json = require("./ordered-json")
local launch = require("./launch")
local runtimes = require("./runtimes")
local text = require("./text")
local types = require("./types")

local RULE = "the fastest yield that lets other tasks and due timers run"

-- A lone task that does nothing but yield gets through one yield in a few
-- microseconds when the yield only passes control on. From this many seconds
-- per yield on, the yield waits for something, and the cell says so.
local ZERO_DELAY = 50e-6

local TIE = 1.05 -- a candidate within 5% of the fastest counts as equally fast
local ENOUGH = 3 -- launches a time needs before it can show that the choice is wrong

-- One runtime's entry in programs/tasks/yields.json.
export type Candidate = {
    code: string,
    interleaves: boolean?,
    timer_fires: boolean?,
    lone_yield_seconds: number?,
    best_seconds: {[string]: number}?, -- by the number of tasks
    launches: {[string]: number}?,
    excluded: string?,
}
export type Entry = {chosen: string, candidates: {[string]: Candidate}}

-- A candidate's times at one size.
export type Times = {median: number?, n: number, low: number?, high: number?, problem: string}

-- A candidate's best time at the small and at the large size.
export type Pair = {small: number?, large: number?}

type Probe = (args: {string | number}) -> launch.Outcome

-- True when `order` is the trace of COUNT tasks that each made the steps a, b
-- and c, with every first step before any second one and every second before
-- any third. That is what a yield through the scheduler gives: at each of its
-- two yields a task lets all the others run.
local function interleaved(order: {string}, count: number): boolean
    local seen: {[string]: boolean} = {}
    for index, name in order do
        local step, task_index = name:match("^([abc])(%d+)$")
        local number = tonumber(task_index)
        if step ~= ("abc"):sub((index - 1) // count + 1, (index - 1) // count + 1) or number == nil or number < 1
            or number > count or tostring(number) ~= task_index or seen[name] then
            return false
        end
        seen[name] = true
    end
    return #order == 3 * count
end

-- The first probe of a yield: three traced tasks. Returns nil when each of a
-- task's two yields let both other tasks run, else what happened.
local function trace_problem(launcher: launch.Launcher, probe: Probe, name: string): string?
    local outcome = probe({3, name})
    if outcome.status == "timeout" then
        return "three tasks never finish: the yield does not resume"
    elseif outcome.status ~= "ok" or outcome.values.done ~= "3" then
        local why = if outcome.reason ~= "" then outcome.reason else launch.tail(launcher, outcome.output, 120)
        return `three tasks give no result ({why})`
    end
    local order = outcome.values.order or ""
    if interleaved(order:split(","), 3) then
        return nil
    end
    return `three tasks run in the order {if order ~= "" then order else "(none printed)"}`
end

-- Judge the output of `tasks timer YIELD`: one task set a 5 ms timer and then
-- only yielded for 0.2 s. Returns the problem and the seconds per yield. There
-- is no problem when the timer fired during the loop: the yield lets due
-- timers run.
local function timer_verdict(values: {[string]: string}): (string?, number?)
    local turns, loop = tonumber(values.yields or ""), tonumber(values.loop_seconds or "")
    if turns == nil or loop == nil then
        return "the timer probe printed no result", nil
    elseif turns < 2 or loop <= 0 then
        return "the timer probe did not yield", nil
    end
    local lone = loop / turns
    local fired = values.timer_seconds or "none"
    if fired == "none" then
        return `a 5 ms timer did not fire during {text.grouped(turns)} yields over {string.format("%.1f", loop)} s`, lone
    end
    local at = tonumber(fired)
    if at == nil then
        return "the timer probe printed no result", nil
    end
    return if at < loop then nil else string.format("a 5 ms timer fired only after the loop, at %.3f s", at), lone
end

-- The second probe: does a due timer run while a task keeps yielding?
local function timer_problem(probe: Probe, name: string): (string?, number?)
    local outcome = probe({"timer", name})
    if outcome.status ~= "ok" then
        return `the timer probe gives no result ({outcome.reason})`, nil
    end
    return timer_verdict(outcome.values)
end

export type Verdict = {trace: string?, timer: string?, lone: number?}

-- Take a yield through both probes, with one runtime's tasks program.
local function probe(launcher: launch.Launcher, runtime: types.Runtime, script: string, name: string, stage: string): Verdict
    local function run(args: {string | number}): launch.Outcome
        return runtimes.run(launcher, runtime, script, args, 30, stage)
    end
    local trace = trace_problem(launcher, run, name)
    if trace ~= nil then
        return {trace = trace}
    end
    local timer, lone = timer_problem(run, name)
    return {timer = timer, lone = lone}
end

-- The entry of yields.json for a runtime. All Fino columns share one.
local function key_of(runtime: types.Runtime): string
    return if runtime.role == "fino" then "fino" else runtime.id
end

-- --------------------------------------------------------------------------
-- The choice among candidates

-- True when these two results at one size show that the winner is faster than
-- the chosen candidate: both have enough launches, and the chosen one's best
-- time is outside the tie margin.
local function beaten(chosen: {low: number?, n: number}, winner: {low: number?, n: number}): boolean
    if winner.n < ENOUGH or chosen.n < ENOUGH or winner.low == nil then
        return false
    end
    return (chosen.low or math.huge) > winner.low * TIE
end

-- The time a candidate enters the choice with at one size: its best time;
-- nothing when it did not finish; and the same for every candidate that
-- finished when there are too few launches to tell them apart.
local function standing(low: number?, launches: number): number?
    if low == nil or launches == 0 then
        return nil
    end
    return if launches >= ENOUGH then low else math.huge
end

-- The winner among the `names` that have `times`. The candidates within the
-- tie margin of the lowest time at the small size are level there; of these
-- the one with the lowest time at the large size is the fastest, and those
-- within the margin of it at that size are level with it. The first of them in
-- the order given wins. A candidate without a time at the small size cannot
-- win; one without a time at the large size loses to one that has it.
local function fastest(names: {string}, times: {[string]: Pair}): string?
    local lowest = math.huge
    for _, pair in times do
        lowest = math.min(lowest, pair.small or math.huge)
    end
    local tied: {string} = {}
    local large: number? = nil
    for _, name in names do
        local pair = times[name]
        if pair ~= nil and pair.small ~= nil and pair.small <= lowest * TIE then
            table.insert(tied, name)
            if pair.large ~= nil then
                large = math.min(large or math.huge, pair.large)
            end
        end
    end
    for _, name in tied do
        local time = times[name].large
        if large == nil or (time ~= nil and time <= large * TIE) then
            return name
        end
    end
    return nil
end

-- A candidate record qualifies when both probes passed.
local function qualifies(candidate: Candidate): boolean
    return candidate.interleaves == true and candidate.timer_fires == true
end

-- The winner by the rule, from the times recorded in an entry. The sizes are
-- the ones any candidate has a time for: the small one, and the large one
-- unless no candidate finished it.
local function recorded_winner(entry: Entry): string?
    local sizes: {number} = {}
    for _, candidate in entry.candidates do
        for count in candidate.best_seconds or {} do
            local size = assert(tonumber(count))
            if not table.find(sizes, size) then
                table.insert(sizes, size)
            end
        end
    end
    table.sort(sizes)
    if #sizes < 1 or #sizes > 2 then
        return nil
    end
    local names = json.keys(entry.candidates)
    local times: {[string]: Pair} = {}
    for _, name in names do
        local candidate = entry.candidates[name]
        local function at(size: number?): number?
            local count = if size then string.format("%d", size) else ""
            return standing((candidate.best_seconds or {})[count], (candidate.launches or {})[count] or 0)
        end
        if qualifies(candidate) then
            times[name] = {small = at(sizes[1]), large = at(sizes[2])}
        end
    end
    return fastest(names, times)
end

-- Why the `chosen` yield of an entry is not the one its own records call for:
-- it fails a probe, or the recorded winner is more than the tie margin ahead
-- at a size where both have enough launches.
local function recorded_problems(entry: Entry): {string}
    local chosen = entry.candidates[entry.chosen]
    if not qualifies(chosen) then
        return {`\`{entry.chosen}\` does not pass both probes`}
    end
    local winner = recorded_winner(entry)
    if winner == nil then
        return {"no candidate that passes both probes has a time"}
    end
    local ahead = entry.candidates[winner]
    local times, launches = ahead.best_seconds or {}, ahead.launches or {}
    local found: {string} = {}
    for _, count in json.keys(times) do
        local own: {low: number?, n: number} = {
            low = (chosen.best_seconds or {})[count] or math.huge,
            n = (chosen.launches or {})[count] or ENOUGH,
        }
        local best: {low: number?, n: number} = {low = times[count], n = launches[count] or 0}
        if beaten(own, best) then
            table.insert(found, `\`{winner}\` is faster at {text.grouped(assert(tonumber(count)))} tasks`)
        end
    end
    return found
end

return {
    RULE = RULE, ZERO_DELAY = ZERO_DELAY, TIE = TIE, ENOUGH = ENOUGH, interleaved = interleaved,
    trace_problem = trace_problem,
    timer_verdict = timer_verdict, probe = probe, key_of = key_of, beaten = beaten, standing = standing,
    fastest = fastest, qualifies = qualifies, recorded_winner = recorded_winner, recorded_problems = recorded_problems,
}
