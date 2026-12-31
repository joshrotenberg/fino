--!strict
-- What the row groups share: the run they belong to, and the loop that takes
-- one program through every runtime.
local fetch = require("./fetch")
local launch = require("./launch")
local load = require("./load")
local rows = require("./rows")
local runtimes = require("./runtimes")
local system = require("./system")
local types = require("./types")

export type Run = {
    ctx: system.Context,
    launcher: launch.Launcher,
    settings: types.Settings,
    runtimes: {types.Runtime},
    manifest: types.Manifest,
    cache: fetch.Cache,
    work: string, -- the run's scratch directory
    stage: string, -- the staged copy of programs/ inside it
    support: string,
    load: load.Watcher,
    unsupported: {[string]: {[string]: string}}, -- why a runtime has no program for a row
    upstream_filter: string?,
    -- What the groups add.
    rows: {rows.Collector},
    notes: {string},
    problems: {string},
    task_yields: {[string]: types.YieldChoice},
    json_strictness: {[string]: types.Strictness},
    suite: types.Suite?,
}

export type Metric = {
    row: rows.Collector,
    key: string, -- the `key=value` word the program prints
    convert: ((value: number, values: {[string]: string}) -> number)?,
}

export type Program = {
    name: string, -- the directory under programs/
    args: (types.Runtime) -> {string | number},
    metrics: {Metric},
    expect: {[string]: string}, -- words that must have these values
    reps: number,
    timeout: number,
    check: ((types.Runtime) -> string?)?, -- what is wrong with what the program left behind
}

local function log(run: Run, message: string)
    launch.log(run.ctx, message)
end

local function add_row(run: Run, row: rows.Collector): rows.Collector
    table.insert(run.rows, row)
    return row
end

-- The same items, starting `by` places later.
local function rotated<T>(items: {T}, by: number): {T}
    local result: {T} = {}
    for index = 1, #items do
        table.insert(result, items[(index - 1 + by) % #items + 1])
    end
    return result
end

-- The script of a program for each runtime. A runtime without one is marked
-- `unsupported` on the rows, with the reason unsupported.json gives.
local function scripts_of(run: Run, name: string, into: {rows.Collector}): {[string]: string}
    local scripts: {[string]: string} = {}
    for _, runtime in run.runtimes do
        local script = runtimes.find_program(run.ctx, runtime, run.stage, name)
        if script ~= nil then
            scripts[runtime.id] = script
        else
            local reason = (run.unsupported[name] or {})[runtime.id] or "no equivalent program"
            for _, row in into do
                rows.mark(row, runtime.id, "unsupported", reason)
            end
        end
    end
    return scripts
end

-- Why an outcome is not a result: a wrong answer, or a missing number.
local function outcome_problem(run: Run, program: Program, runtime: types.Runtime, outcome: launch.Outcome): string?
    for key, wanted in program.expect do
        local found = outcome.values[key]
        if found ~= wanted then
            return `expected {key}={wanted}, got {key}={found or "nothing"} ({launch.tail(run.launcher, outcome.output, 120)})`
        end
    end
    local problem = if program.check then program.check(runtime) else nil
    if problem ~= nil then
        return problem
    end
    for _, metric in program.metrics do
        if tonumber(outcome.values[metric.key] or "") == nil then
            return `program did not print {metric.key}= ({launch.tail(run.launcher, outcome.output, 120)})`
        end
    end
    return nil
end

-- Run a program `reps` times per runtime, one runtime after another within
-- each repetition, and feed the metrics. A wrong answer, a crash or a timeout
-- stops that runtime for these rows and is recorded instead of a time.
local function program(run: Run, wanted: Program)
    local into: {rows.Collector} = {}
    local loads: {{[string]: load.Seen}} = {}
    for _, metric in wanted.metrics do
        table.insert(into, metric.row)
        table.insert(loads, metric.row.load)
    end
    local scripts = scripts_of(run, wanted.name, into)
    for rep = 0, wanted.reps - 1 do
        for _, runtime in rotated(run.runtimes, rep) do
            local script = scripts[runtime.id]
            if script == nil or rows.stopped(into[1], runtime.id) then
                continue
            end
            local args = wanted.args(runtime)
            local outcome = load.watch(run.load, loads, runtime.id, function()
                return runtimes.run(run.launcher, runtime, script, args, wanted.timeout, run.stage)
            end)
            if outcome.status == "ok" then
                local problem = outcome_problem(run, wanted, runtime, outcome)
                outcome = if problem then launch.failed(problem) else outcome
            end
            if outcome.status ~= "ok" then
                log(run, `  {into[1].id} {runtime.id}: {outcome.status}: {outcome.reason}`)
                for _, row in into do
                    rows.mark(row, runtime.id, outcome.status, outcome.reason)
                end
                continue
            end
            for _, metric in wanted.metrics do
                local value = assert(tonumber(outcome.values[metric.key]))
                rows.add(metric.row, runtime.id, if metric.convert then metric.convert(value, outcome.values) else value)
            end
        end
    end
end

-- Mark every runtime, or those that are keys of `among`, as skipped.
local function skip<T>(run: Run, into: {rows.Collector}, reason: string, among: {[string]: T}?)
    for _, runtime in run.runtimes do
        if among == nil or among[runtime.id] ~= nil then
            for _, row in into do
                rows.mark(row, runtime.id, "skipped", reason)
            end
        end
    end
end

return {log = log, add_row = add_row, rotated = rotated, scripts_of = scripts_of, program = program, skip = skip}
