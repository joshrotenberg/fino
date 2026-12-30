--!strict
-- The yield of the tasks rows: the probes, the choice and the recorded evidence.
local fs = require("@fino/fs")
local json = require("../lib/ordered-json")
local load = require("../lib/load")
local measure = require("../lib/measure")
local regex = require("@fino/regex")
local results = require("../lib/results")
local rows = require("../lib/rows")
local scoreboard = require("../scoreboard")
local support = require("./support")
local tasks = require("../lib/groups/tasks")
local test = require("@fino/test")
local text = require("../lib/text")
local types = require("../lib/types")
local yields = require("../lib/yields")

local same, near, contains = support.same, support.near, support.contains

local function recorded(ctx: any): {[string]: yields.Entry}
    local entries = support.read_json(ctx, "programs/tasks/yields.json")
    entries.about = nil
    return entries
end

local function one_line(value: string): string
    return (value:gsub("%s+%-%-%s+", " "):gsub("%s+", " "))
end

-- What a tasks program prints for a yield that passes both probes.
local PASSES = {
    trace = "done=3 order=a1,a2,a3,b1,b2,b3,c1,c2,c3",
    timer = "yields=88164 loop_seconds=0.200002 timer_seconds=0.007570",
}
type Answers = {trace: string?, timer: string?}

-- Run the tasks group with shell scripts for runtimes. Each logs its
-- arguments, answers the probes as given, and answers a count with a time.
local function run_group(real: any, answers: {[string]: Answers}, check: (measure.Run, {[string]: types.Row}, string) -> ())
    local ctx = support.quiet(real)
    support.with_directory(ctx, function(directory)
        local columns: {types.Runtime} = {}
        fs.mkdir(ctx, `{directory}/tasks`)
        fs.write(ctx, `{directory}/tasks/yields.json`, support.read(ctx, "programs/tasks/yields.json"))
        for _, id in {"fino-candidate", "lune", "zune", "seal"} do
            local column = support.column(id, if id == "fino-candidate" then "fino" else nil)
            local own: Answers = answers[id] or {}
            column.command = {"/bin/sh", "{script}"}
            if id ~= "seal" then
                fs.write(ctx, `{directory}/tasks/{id}.sh`, `echo "{id} $*" >>{directory}/launches\n`
                    .. `case $1 in 3) echo {own.trace or PASSES.trace} ;; timer) echo {own.timer or PASSES.timer} ;;`
                    .. ` *) echo done=$1 seconds=0.5 ;; esac\n`)
            end
            table.insert(columns, column)
        end
        local none: any = {}
        local run: measure.Run = {
            ctx = ctx, launcher = {ctx = ctx, scrub = {}}, settings = results.settings_from({quick = true}),
            runtimes = columns, manifest = none, cache = none, work = directory, stage = directory, support = directory,
            load = load.new(load.readings(ctx)), unsupported = {tasks = {seal = "no scheduler"}}, rows = {}, notes = {},
            problems = {}, task_yields = {}, json_strictness = {},
        }
        tasks(run)
        local finished: {[string]: types.Row} = {}
        for _, row in run.rows do
            finished[row.id] = rows.finish(row, columns, {}, 4)
        end
        test.equal(#run.rows, 2)
        check(run, finished, fs.read(ctx, `{directory}/launches`))
    end)
end

return {
    ["the trace of an interleaving yield"] = function()
        local function interleaved(trace: string): boolean
            return yields.interleaved(trace:split(","), 3)
        end
        test.equal(interleaved("a1,a2,a3,b1,b2,b3,c1,c2,c3"), true)
        test.equal(interleaved("a1,a2,a3,b3,b1,b2,c2,c3,c1"), true) -- any order within a step
        -- A yield that returns at once runs every task to its end before the next starts.
        test.equal(interleaved("a1,b1,c1,a2,b2,c2,a3,b3,c3"), false)
        test.equal(interleaved("a1,a2,a3,b1,c1,b2,b3,c2,c3"), false)
        test.equal(interleaved("a1,a2,a3,b1,b2,b3,c1,c2"), false) -- a task that never finished
        test.equal(interleaved("a1,a2,a3,b1,b2,b3,c1,c2,c3,c3"), false)
        test.equal(interleaved(""), false)
    end,

    ["what the trace probe says about a program that does not answer"] = function(ctx)
        local function problem(outcome: {status: string, reason: string, values: {[string]: string}, output: string}): string?
            return yields.trace_problem({ctx = ctx, scrub = {}}, function() return outcome end, "wait")
        end
        test.equal(problem({status = "timeout", reason = "no result within 30 s", values = {}, output = ""}),
            "three tasks never finish: the yield does not resume")
        test.equal(problem({status = "failed", reason = "exit 1: no", values = {}, output = ""}),
            "three tasks give no result (exit 1: no)")
        test.equal(problem({status = "ok", reason = "", values = {done = "3"}, output = ""}),
            "three tasks run in the order (none printed)")
    end,

    ["the timer verdict"] = function()
        local problem, lone = yields.timer_verdict(
            {yields = "88164", loop_seconds = "0.200002", timer_seconds = "0.007570"})
        test.equal(problem, nil)
        near(lone, 0.200002 / 88164)
        -- Zune's defer idiom: two million yields, and the timer still waiting.
        problem, lone = yields.timer_verdict({yields = "2133330", loop_seconds = "0.200000", timer_seconds = "none"})
        contains(problem, "did not fire during 2,133,330 yields")
        near(lone, 0.2 / 2133330)
        contains(yields.timer_verdict({yields = "9", loop_seconds = "0.2", timer_seconds = "0.31"}), "only after the loop")
        problem, lone = yields.timer_verdict({done = "3"})
        test.equal(problem, "the timer probe printed no result")
        test.equal(lone, nil)
        test.equal((yields.timer_verdict({yields = "1", loop_seconds = "0.2", timer_seconds = "0.005"})),
            "the timer probe did not yield")
        test.equal((yields.timer_verdict({yields = "9", loop_seconds = "0.2", timer_seconds = "soon"})),
            "the timer probe printed no result")
    end,

    ["the rule is one sentence everywhere"] = function(ctx)
        test.equal(yields.RULE, "the fastest yield that lets other tasks and due timers run")
        contains(one_line(support.read(ctx, "README.md")), yields.RULE)
        contains(support.read_json(ctx, "programs/tasks/yields.json").about, yields.RULE)
        contains(one_line(support.read(ctx, "yield_candidates.luau")), yields.RULE)
        for _, group in scoreboard.GROUPS do
            if group.id == "tasks" then
                contains(group.about, yields.RULE)
            end
        end
    end,

    ["every candidate records both probes"] = function(ctx)
        local entries = recorded(ctx)
        local names = json.keys(entries)
        table.sort(names)
        test.equal(table.concat(names, " "), "bun fino lune lute node zune")
        local fields = {"code", "interleaves", "timer_fires", "lone_yield_seconds", "best_seconds", "launches", "excluded"}
        for name, entry in entries do
            for candidate, record in entry.candidates do
                local where = `{name} {candidate}`
                assert(type(record.code) == "string" and type(record.interleaves) == "boolean", where)
                if record.interleaves then
                    local best, launches = json.keys(record.best_seconds or {}), json.keys(record.launches or {})
                    assert(type(record.timer_fires) == "boolean" and (record.lone_yield_seconds or 0) > 0, where)
                    assert(#best > 0 and table.concat(best) == table.concat(launches), where)
                end
                -- The reason is there exactly when a probe failed: nobody excludes by hand.
                assert((record.excluded ~= nil) == not yields.qualifies(record), where)
                for _, field in json.keys(record :: any) do
                    assert(table.find(fields, field), `{where}: {field}`)
                end
            end
        end
    end,

    ["every chosen yield is the fastest that passes both probes"] = function(ctx)
        for name, entry in recorded(ctx) do
            test.equal(table.concat(yields.recorded_problems(entry), "; "), "")
            test.equal(`{name} {entry.chosen}`, `{name} {yields.recorded_winner(entry)}`)
        end
    end,

    ["a yield that starves timers never wins"] = function(ctx)
        local entry: yields.Entry = json.decode([[{"chosen": "defer_self", "candidates": {
            "defer_self": {"code": "defer", "interleaves": true, "timer_fires": false, "lone_yield_seconds": 1e-7,
                "best_seconds": {"16000": 0.016, "1000000": 1.44}, "launches": {"16000": 15, "1000000": 5},
                "excluded": "a 5 ms timer did not fire"},
            "delay0": {"code": "task.delay(0)", "interleaves": true, "timer_fires": true, "lone_yield_seconds": 1e-4,
                "best_seconds": {"16000": 0.026, "1000000": 2.1}, "launches": {"16000": 15, "1000000": 5}},
            "wait": {"code": "task.wait()", "interleaves": true, "timer_fires": true, "lone_yield_seconds": 1e-4,
                "best_seconds": {"16000": 0.020, "1000000": 1.75}, "launches": {"16000": 15, "1000000": 5}},
            "stuck": {"code": "never", "interleaves": false, "excluded": "three tasks never finish"}}}]])
        test.equal(yields.recorded_winner(entry), "wait")
        same(yields.recorded_problems(entry), {"`defer_self` does not pass both probes"})
        entry.chosen = "wait"
        test.equal(#yields.recorded_problems(entry), 0)
        entry.chosen = "delay0"
        same(yields.recorded_problems(entry),
            {"`wait` is faster at 16,000 tasks", "`wait` is faster at 1,000,000 tasks"})
        test.equal(yields.qualifies(entry.candidates.defer_self), false)
        test.equal(yields.qualifies(entry.candidates.stuck), false)
        -- What was measured for the pinned runtimes, as recorded: these never qualify.
        local entries = recorded(ctx)
        for _, pair in {
            {"zune", "defer_self"}, {"bun", "microtask"}, {"bun", "next_tick"}, {"node", "microtask"}, {"node", "next_tick"},
        } do
            local record = entries[pair[1]].candidates[pair[2]]
            test.equal(record.interleaves, true)
            test.equal(record.timer_fires, false)
            contains(record.excluded, "timer")
            assert(entries[pair[1]].chosen ~= pair[2])
        end
    end,

    ["the fastest of the candidates"] = function()
        local function fastest(...: {any}): string?
            local names: {string} = {}
            local times: {[string]: yields.Pair} = {}
            for _, given in {...} do
                table.insert(names, given[1])
                times[given[1]] = {small = given[2], large = given[3]}
            end
            return yields.fastest(names, times)
        end
        test.equal(fastest({"wait", 0.036, 4.7}, {"defer", 0.023, 2.4}), "defer")
        -- Within 5% at 16,000 tasks: the time at 1,000,000 decides.
        test.equal(fastest({"defer", 0.0232, 2.42}, {"deferSelf", 0.0242, 2.16}, {"wait", 0.036, 4.7}), "deferSelf")
        test.equal(fastest({"a", 0.1}, {"b", 0.104, 3}), "b") -- a did not finish a million
        test.equal(fastest({"a", 0.1}, {"b", 0.102}), "a")
        -- Level at both sizes: the first listed wins, whichever is a hair ahead.
        test.equal(fastest({"wait", 0.0223, 1.68}, {"wait0", 0.0223, 1.69}, {"delay0", 0.0217, 1.67}), "wait")
        test.equal(fastest({"delay0", 0.0217, 1.67}, {"wait", 0.0223, 1.68}), "delay0")
        test.equal(fastest({"wait", 0.0223, 1.8}, {"delay0", 0.0217, 1.67}), "delay0") -- 8% at a million
        test.equal(fastest({"a"}, {"b", 0.5}), "b")
        test.equal(fastest({"a"}), nil)
        test.equal(fastest(), nil)
    end,

    ["too few launches separate nobody"] = function()
        local standing = yields.standing
        test.equal(standing(0.25, 15), 0.25)
        test.equal(standing(20.07, 1), math.huge)
        test.equal(standing(nil, 0), nil)
        local names = {"wait", "wait0"}
        -- One launch each at the large size, 11% apart: level, so the first listed wins.
        test.equal(yields.fastest(names, {
            wait = {small = standing(0.0872, 15), large = standing(20.07, 1)},
            wait0 = {small = standing(0.0882, 15), large = standing(18.04, 1)},
        }), "wait")
        -- A candidate that did not finish the large size is still behind one that did.
        test.equal(yields.fastest(names, {
            wait = {small = standing(0.0872, 15), large = standing(nil, 0)},
            wait0 = {small = standing(0.0882, 15), large = standing(18.04, 1)},
        }), "wait0")
        local entry: yields.Entry = json.decode([[{"chosen": "wait", "candidates": {
            "wait": {"code": "wait", "interleaves": true, "timer_fires": true, "lone_yield_seconds": 1e-6,
                "best_seconds": {"2000": 0.0872, "16000": 20.07}, "launches": {"2000": 15, "16000": 1}},
            "wait0": {"code": "wait0", "interleaves": true, "timer_fires": true, "lone_yield_seconds": 1e-6,
                "best_seconds": {"2000": 0.0882, "16000": 18.04}, "launches": {"2000": 15, "16000": 1}}}}]])
        test.equal(yields.recorded_winner(entry), "wait")
        test.equal(#yields.recorded_problems(entry), 0)
    end,

    ["a choice is wrong only on enough launches"] = function()
        test.equal(yields.beaten({low = 0.036, n = 7}, {low = 0.021, n = 7}), true)
        test.equal(yields.beaten({low = 0.0208, n = 7}, {low = 0.02, n = 7}), false) -- within 5%
        -- One 55 s launch each on a shared machine: 9% apart is not evidence.
        test.equal(yields.beaten({low = 57.14, n = 1}, {low = 52.29, n = 1}), false)
        test.equal(yields.beaten({n = 0}, {n = 0}), false) -- neither finished
    end,

    ["the scoreboard runs both probes for the chosen yield"] = function(ctx)
        run_group(ctx, {}, function(run, finished, launches)
            local zune = recorded(ctx).zune.chosen
            for _, line in {
                "fino-candidate 3 wait\nfino-candidate timer wait\n", "lune 3 wait\nlune timer wait\n",
                `zune 3 {zune}\nzune timer {zune}\n`, "lune 16000 wait\n", "lune 1000000 wait\n",
            } do
                contains(launches, line)
            end
            for _, row in finished do
                for _, id in {"fino-candidate", "lune", "zune"} do
                    test.equal(row.cells[id].status, "ok")
                    test.equal(row.cells[id].note, nil)
                    test.equal(row.cells[id].median, 0.5)
                end
                same(row.cells.seal, {status = "unsupported", reason = "no scheduler"})
            end
            test.equal(run.task_yields["fino-candidate"].zero_delay, true)
            test.equal(run.task_yields["fino-candidate"].code, "scope.wait()")
            test.equal(run.task_yields.lune.code, "task.wait()")
            test.equal(run.task_yields.seal, nil)
        end)
    end,

    ["a chosen yield that starves the timer fails the rows"] = function(ctx)
        run_group(ctx, {zune = {timer = "yields=2133330 loop_seconds=0.200000 timer_seconds=none"}},
            function(_, finished, launches)
                for _, row in finished do
                    test.equal(row.cells.lune.status, "ok")
                    test.equal(row.cells.zune.status, "failed")
                    contains(row.cells.zune.reason,
                        "does not qualify: a 5 ms timer did not fire during 2,133,330 yields")
                end
                support.lacks(launches, "zune 16000")
            end)
    end,

    ["a chosen yield that does not interleave fails the rows"] = function(ctx)
        run_group(ctx, {
            ["fino-candidate"] = {trace = "done=3 order=a1,b1,c1,a2,b2,c2,a3,b3,c3"}, lune = {trace = "done=2"},
        }, function(_, finished, launches)
            support.lacks(launches, "fino-candidate timer")
            for _, row in finished do
                test.equal(row.cells.zune.status, "ok")
                test.equal(row.cells["fino-candidate"].status, "failed")
                contains(row.cells["fino-candidate"].reason, "three tasks run in the order a1,b1,c1")
                contains(row.cells.lune.reason, "three tasks give no result (done=2)")
            end
        end)
    end,

    ["a yield that waits is annotated from the probe"] = function(ctx)
        run_group(ctx, {lune = {timer = "yields=185 loop_seconds=0.200108 timer_seconds=0.005146"}},
            function(run, finished)
                for _, row in finished do
                    test.equal(row.cells.lune.status, "ok")
                    test.equal(row.cells.lune.note, "not zero-delay: a lone task.wait() takes 1.1 ms")
                    test.equal(row.cells.zune.note, nil)
                end
                test.equal(run.task_yields.lune.zero_delay, false)
            end)
        test.equal(text.duration(0.2 / 1831), "109 µs")
        test.equal(text.duration(0.2 / 88164), "2.3 µs")
    end,

    ["every program implements every candidate and both probes"] = function(ctx)
        local files = {
            fino = "fino.luau", lune = "lune.luau", lute = "lute.luau", zune = "zune.luau", bun = "js.mjs", node = "js.mjs",
        }
        for name, entry in recorded(ctx) do
            local source = support.read(ctx, `programs/tasks/{files[name]}`)
            for candidate in entry.candidates do
                assert(regex.find(`(?m)^\\s+{candidate}(: | = )`, source), `{name} {candidate}`)
            end
            assert(regex.find('mode ===? "timer"', source), name)
            contains(source, "timer_seconds=")
            contains(source, "order=")
        end
    end,

    ["the Fino program yields the documented way"] = function(ctx)
        local entry = recorded(ctx).fino
        test.equal(entry.candidates[entry.chosen].code, "scope.wait()")
        for name, record in entry.candidates do
            assert(yields.qualifies(record), name)
        end
        local source = support.read(ctx, "programs/tasks/fino.luau")
        contains(source, "wait = scope.wait :: any,")
        support.lacks(source, "coroutine.yield")
    end,
}
