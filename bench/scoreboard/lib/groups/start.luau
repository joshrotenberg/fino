--!strict
-- Start: a script that prints one line, its peak memory and the executable's size.
local fs = require("@fino/fs")
local json = require("@fino/json")
local launch = require("../launch")
local load = require("../load")
local measure = require("../measure")
local process = require("@fino/process")
local rows = require("../rows")
local runtimes = require("../runtimes")
local system = require("../system")
local text = require("../text")
local types = require("../types")

local GREETING = "Hello, World!\n"
local GNU_TIME = "/usr/bin/time"

-- What is wrong with the hello script: it must print its line and nothing else.
local function greeting_problem(run: measure.Run, runtime: types.Runtime, argv: {string}): string?
    local ok, result = system.try(run.ctx, process.run, run.ctx, argv, {
        cwd = run.stage, env = runtimes.environment(runtime.env), timeout_ms = run.settings.timeout * 1000,
    } :: process.RunOptions)
    if not ok then
        return `the hello script did not run: {text.failure_message(result)}`
    end
    local said = result :: process.RunResult
    if said.success and said.stdout == GREETING then
        return nil
    end
    return `expected 'Hello, World!' on standard output, got exit {launch.exit_code(said)} and`
        .. ` "{text.excerpt(text.valid_utf8(said.stdout or ""), 80)}"`
end

-- One sample per launch, in rounds that take the runtimes in turn.
local function start_times(run: measure.Run, row: rows.Collector, commands: {[string]: {string}})
    local hyperfine = system.which(run.ctx, "hyperfine")
    if hyperfine == nil then
        table.insert(run.problems, "hyperfine is not installed: the start row was not measured")
        measure.skip(run, {row}, "hyperfine is not installed", commands)
        return
    end
    local settings = run.settings
    local export = `{run.work}/hyperfine.json`
    for round = 0, settings.start_rounds - 1 do
        for _, runtime in measure.rotated(run.runtimes, round) do
            local command = commands[runtime.id]
            if command == nil or rows.stopped(row, runtime.id) then
                continue
            end
            local result = load.watch(run.load, {row.load}, runtime.id, function()
                return launch.capture(run.launcher, {
                    hyperfine, "-N", "--warmup", tostring(settings.start_warmup), "--runs", tostring(settings.start_runs),
                    "--export-json", export, text.shell_join(command),
                }, nil, {cwd = run.stage, env = runtimes.environment(runtime.env)})
            end)
            if result.exit ~= 0 then
                rows.mark(row, runtime.id, "failed", `hyperfine: {launch.tail(run.launcher, result.kept)}`)
                continue
            end
            for _, seconds in (json.decode(fs.read(run.ctx, export)) :: any).results[1].times do
                rows.add(row, runtime.id, seconds)
            end
        end
    end
end

-- The maximum resident set of the hello script. A process this harness starts
-- would report at least the harness's own size, because the high-water mark
-- survives fork and exec; GNU time is small enough not to matter.
local function peak_memory(run: measure.Run, row: rows.Collector, commands: {[string]: {string}})
    if not system.is_executable(run.ctx, GNU_TIME) then
        table.insert(run.notes, `Peak memory was not measured: GNU time ({GNU_TIME}) is not installed.`)
        measure.skip(run, {row}, `GNU time ({GNU_TIME}) is not installed`, commands)
        return
    end
    local report = `{run.work}/time.txt`
    for rep = 0, run.settings.rss_runs - 1 do
        for _, runtime in measure.rotated(run.runtimes, rep) do
            local command = commands[runtime.id]
            if command == nil or rows.stopped(row, runtime.id) then
                continue
            end
            local argv = {GNU_TIME, "-f", "%M", "-o", report}
            table.move(command, 1, #command, #argv + 1, argv)
            local result = load.watch(run.load, {row.load}, runtime.id, function()
                return launch.capture(run.launcher, argv, nil, {cwd = run.stage, env = runtimes.environment(runtime.env)})
            end)
            if result.exit ~= 0 then
                rows.mark(row, runtime.id, "failed", `exit {result.exit}`)
            else
                local kilobytes = tonumber(fs.read(run.ctx, report):match("(%d+)%s*$") or "")
                rows.add(row, runtime.id, assert(kilobytes, "GNU time reported no size") * 1024)
            end
        end
    end
end

return function(run: measure.Run)
    local settings = run.settings
    local start = measure.add_row(run, rows.new("start-hello", "start", "Start a hello script", "s", "lower",
        `hyperfine -N --warmup {settings.start_warmup}, {settings.start_rounds * settings.start_runs} runs`
            .. ` in {text.plural(settings.start_rounds, "interleaved round")} of {settings.start_runs}`))
    local memory = measure.add_row(run, rows.new("start-rss", "start", "Peak memory of the hello script", "bytes", "lower",
        `maximum resident set size from GNU time, median of {text.plural(settings.rss_runs, "run")}`))
    local size = measure.add_row(run, rows.new("start-binary", "start", "Executable size", "bytes", "lower",
        "size of the runtime's executable file"))
    local scripts = measure.scripts_of(run, "hello", {start, memory})
    local commands: {[string]: {string}} = {}
    for _, runtime in run.runtimes do
        rows.add(size, runtime.id, assert(runtime.info.binary_bytes))
        local script = scripts[runtime.id]
        if script == nil then
            continue
        end
        local argv = runtimes.argv(runtime, script)
        local problem = greeting_problem(run, runtime, argv)
        if problem ~= nil then
            rows.mark(start, runtime.id, "failed", problem)
            rows.mark(memory, runtime.id, "failed", problem)
        else
            commands[runtime.id] = argv
        end
    end
    start_times(run, start, commands)
    peak_memory(run, memory, commands)
end
