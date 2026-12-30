--!strict
-- VM: three micro loops, and upstream Luau's own benchmark suite.
local fetch = require("../fetch")
local fs = require("@fino/fs")
local launch = require("../launch")
local load = require("../load")
local measure = require("../measure")
local regex = require("@fino/regex")
local rows = require("../rows")
local runtimes = require("../runtimes")
local suite = require("../suite")
local text = require("../text")
local types = require("../types")

type Loop = {program: string, title: string, about: string, result: string}

local LOOPS: {Loop} = {
    {program = "fib", title = "fib(32)", about = "naive recursion", result = "2178309"},
    {program = "loop", title = "30,000,000-iteration loop", about = "a modulo, a multiply and an add per iteration",
        result = "44999998.5"},
    {program = "floor", title = "10,000,000 math.floor calls", about = "one builtin call per iteration",
        result = "16666665000000"},
}

local function directory_of(file: string): string
    return file:match("^(.*)/[^/]*$") or ""
end

local function staged_name(file: string): string
    return (file:gsub("%.%w+$", "")) .. ".luau"
end

-- Copy upstream's bench tree into the work directory, ready to run.
--
-- Three mechanical changes make the programs portable across runtimes and are
-- applied for every runtime alike: each file is staged as `.luau` (Fino runs a
-- `.lua` entry as a module, not a script), the three-way import of
-- bench_support becomes a plain relative `require` (some runtimes define a
-- `script` global), and bench_support itself is the scoreboard's stand-in so
-- the run count is under the harness's control. Returns the staged programs,
-- as upstream paths.
local function stage_suite(run: measure.Run, tree: string, kept: {string}): {string}
    local ctx = run.ctx
    local root = `{run.work}/luau-bench`
    local resources: {[string]: boolean} = {}
    for _, file in kept do
        if file:find("/bench_resource_directory$") then
            resources[directory_of(file)] = true
        end
    end
    local programs: {string} = {}
    for _, file in kept do
        if not (file:find("%.lua$") or file:find("%.luau$")) or file == "bench/bench_support.lua" then
            continue
        end
        local depth = select(2, file:gsub("/", "")) - 1
        local relative = if depth > 0 then ("../"):rep(depth) else "./"
        local source, imports = suite.replace_import(fs.read(ctx, `{tree}/{file}`), `{relative}bench_support`)
        local target = `{root}/{staged_name(file)}`
        fs.mkdir(ctx, directory_of(target), {parents = true})
        fs.write(ctx, target, source)
        local in_suite = false
        for _, directory in fetch.UPSTREAM_BENCH_DIRS do
            in_suite = in_suite or text.starts_with(file, `{directory}/`)
        end
        if in_suite and imports > 0 and not resources[directory_of(file)] then
            table.insert(programs, file)
        end
    end
    local support = fs.read(ctx, `{run.support}/bench_support.luau`)
    fs.write(ctx, `{root}/bench/bench_support.luau`, (support:gsub("__RUNS__", tostring(run.settings.bench_inner_runs))))
    return programs
end

local function run_suite(run: measure.Run)
    local settings = run.settings
    local spec = run.manifest.data["luau-bench"]
    local row = measure.add_row(run, rows.new("vm-luau-bench", "vm", "Luau benchmark suite", "s", "lower"))
    local members: {types.Runtime} = {}
    for _, runtime in run.runtimes do
        if runtime.family == "luau" then
            table.insert(members, runtime)
        else
            rows.mark(row, runtime.id, "unsupported", "the suite is Luau source")
        end
    end
    local tree, index, problem = fetch.fetch_upstream_bench(run.cache, spec, run.manifest.held_back)
    if tree == nil or index == nil then
        table.insert(run.problems, `the Luau benchmark suite is unavailable: {problem}`)
        for _, runtime in members do
            rows.mark(row, runtime.id, "skipped", problem or "")
        end
        return
    end
    local programs: {string} = {}
    for _, file in stage_suite(run, tree, index.kept) do
        if run.upstream_filter == nil or regex.find(run.upstream_filter, file) ~= nil then
            table.insert(programs, file)
        end
    end
    measure.log(run, `luau-bench: {#programs} programs, {index.held_back} files held back,`
        .. ` {settings.bench_launches} launches x {settings.bench_inner_runs} runs`)

    local measured: suite.Measured = {samples = {}, failures = {}}
    local root = `{run.work}/luau-bench`
    for number, file in programs do
        measured.samples[file] = {}
        measured.failures[file] = {}
        for launch_index = 0, settings.bench_launches - 1 do
            for _, runtime in measure.rotated(members, number - 1 + launch_index) do
                if measured.failures[file][runtime.id] ~= nil then
                    continue
                end
                local outcome = load.watch(run.load, {row.load}, runtime.id, function()
                    return runtimes.run(run.launcher, runtime, `{root}/{staged_name(file)}`, {}, settings.bench_timeout,
                        `{root}/bench`)
                end)
                local complete = outcome.status == "ok" and suite.add_samples(measured, file, runtime.id, outcome.output)
                if not complete then
                    local reason = outcome.reason
                    if outcome.status == "ok" then
                        reason = `no benchmark result in the output ({launch.tail(run.launcher, outcome.output, 120)})`
                    end
                    measured.failures[file][runtime.id] = {
                        status = if outcome.status == "ok" then "failed" else outcome.status, reason = reason,
                    }
                    measured.samples[file][runtime.id] = nil
                end
            end
        end
    end

    local report = suite.report(run.manifest.expected_failures or {}, members, programs, measured)
    if report.summary.reference == nil then
        table.insert(run.notes, "The stock luau CLI was not in this run, so the programs that run standalone were taken to"
            .. " be those at least one runtime did not fail.")
    end
    row.detail = `geometric mean over {report.summary.benchmarks_in_mean} benchmarks from the {#report.summary.compared}`
        .. ` compared programs; {text.plural(settings.bench_launches, "launch")} of`
        .. ` {text.plural(settings.bench_inner_runs, "run")} each`
    for _, runtime in members do
        rows.decide(row, runtime.id, report.cells[runtime.id])
    end
    table.move(report.problems, 1, #report.problems, #run.problems + 1, run.problems)
    run.suite = suite.describe(report, {
        source = spec.url, directories = fetch.UPSTREAM_BENCH_DIRS, held_back = index.held_back,
        programs = #programs, launches = settings.bench_launches, inner_runs = settings.bench_inner_runs,
    })
end

return function(run: measure.Run)
    local reps = run.settings.reps
    for _, loop in LOOPS do
        local row = measure.add_row(run, rows.new(`vm-{loop.program}`, "vm", loop.title, "s", "lower",
            `{loop.about}; in-script time, median of {text.plural(reps, "launch")}`))
        measure.program(run, {
            name = loop.program,
            args = function() return {} end,
            metrics = {{row = row, key = "seconds"}},
            expect = {result = loop.result},
            reps = reps,
            timeout = run.settings.timeout,
        })
    end
    run_suite(run)
end
