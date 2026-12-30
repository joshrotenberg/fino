--!strict
-- Tasks: spawn N tasks that each yield to the scheduler twice.
local fs = require("@fino/fs")
local json = require("../ordered-json")
local measure = require("../measure")
local rows = require("../rows")
local text = require("../text")
local types = require("../types")
local yields = require("../yields")

local COUNTS = {16_000, 1_000_000}

return function(run: measure.Run)
    local settings = run.settings
    local entries: {[string]: yields.Entry} = json.decode(fs.read(run.ctx, `{run.stage}/tasks/yields.json`))
    local timed: {rows.Collector} = {}
    for _, count in COUNTS do
        table.insert(timed, measure.add_row(run, rows.new(`tasks-{count}`, "tasks", `Spawn {text.grouped(count)} tasks`,
            "s", "lower", `each task yields twice; in-script time, median of {text.plural(settings.task_reps, "launch")},`
                .. ` {string.format("%g", settings.task_timeout)} s limit`)))
    end
    local function fail(runtime: types.Runtime, reason: string)
        for _, row in timed do
            rows.mark(row, runtime.id, "failed", reason)
        end
    end
    local scripts = measure.scripts_of(run, "tasks", timed)
    for _, runtime in run.runtimes do
        local script = scripts[runtime.id]
        if script == nil then
            continue
        end
        local entry = entries[yields.key_of(runtime)]
        if entry == nil then
            fail(runtime, "programs/tasks/yields.json chooses no yield for this runtime")
            continue
        end
        -- Both probes, again, on this machine and this binary: a row is a time
        -- only if the chosen yield lets other tasks and due timers run.
        local code = entry.candidates[entry.chosen].code
        local verdict = yields.probe(run.launcher, runtime, script, entry.chosen, run.stage)
        local problem = verdict.trace or verdict.timer
        local choice: types.YieldChoice = {
            name = entry.chosen, code = code, note = "", lone_yield_seconds = verdict.lone,
            zero_delay = verdict.lone ~= nil and verdict.lone < yields.ZERO_DELAY,
        }
        run.task_yields[runtime.id] = choice
        if problem ~= nil then
            measure.log(run, `  tasks {runtime.id}: the yield \`{code}\` does not qualify: {problem}`)
            fail(runtime, `the yield \`{code}\` does not qualify: {problem}`)
        elseif not choice.zero_delay then
            choice.note = `not zero-delay: a lone {code} takes {text.duration(verdict.lone or 0)}`
            for _, row in timed do
                row.notes[runtime.id] = choice.note
            end
        end
    end
    for index, count in COUNTS do
        measure.program(run, {
            name = "tasks",
            args = function(runtime)
                return {count, run.task_yields[runtime.id].name}
            end,
            metrics = {{row = timed[index], key = "seconds"}},
            expect = {done = tostring(count)},
            reps = settings.task_reps,
            timeout = settings.task_timeout,
        })
    end
end
