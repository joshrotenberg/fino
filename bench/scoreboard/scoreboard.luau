--!strict
-- Build the Fino scoreboard: one table of Luau runtimes, measured head to head.
--
--     fino bench/scoreboard/scoreboard.luau --fino main=target/release/fino
--
-- downloads the runtimes pinned in manifest.json, runs every row for every
-- runtime and writes results.json and a self-contained index.html. See
-- README.md next to this file for how rows are defined.
local command = require("./lib/command")
local fetch = require("./lib/fetch")
local fs = require("@fino/fs")
local guard = require("./lib/guard")
local http = require("./lib/groups/http")
local io = require("@fino/io")
local json = require("./lib/ordered-json")
local json_group = require("./lib/groups/json")
local io_group = require("./lib/groups/io")
local launch = require("./lib/launch")
local load = require("./lib/load")
local manifest_rules = require("./lib/manifest")
local measure = require("./lib/measure")
local page = require("./lib/page")
local results_file = require("./lib/results")
local rows = require("./lib/rows")
local runtimes = require("./lib/runtimes")
local start = require("./lib/groups/start")
local system = require("./lib/system")
local task = require("@fino/task")
local tasks = require("./lib/groups/tasks")
local text = require("./lib/text")
local types = require("./lib/types")
local vm = require("./lib/groups/vm")
local words = require("./lib/words")
local yields = require("./lib/yields")

local HERE = debug.info(1, "s"):match("^(.*)/") or "."

export type Group = {id: string, title: string, about: string, run: (measure.Run) -> ()}

local GROUPS: {Group} = {
    {id = "start", title = "Start", about = "A script that prints one line, started cold 200 times.", run = start},
    {id = "http", title = "HTTP", about = "TechEmpower plaintext and JSON responses under wrk, two client threads,"
        .. " every response checked. A cell with socket errors on more than"
        .. ` {text.whole_percent(http.ERROR_LIMIT)} of its requests is not ranked.`, run = http.group},
    {id = "tasks", title = "Tasks", about = "Spawn N tasks that each yield to the scheduler twice. Each runtime uses"
        .. ` {yields.RULE}.`, run = tasks},
    {id = "vm", title = "VM", about = "CPU-bound Luau: three micro loops and upstream Luau's own benchmark suite."
        .. " A runtime needs every compared program of the suite to get a mean.", run = vm},
    {id = "json", title = "JSON", about = "Decode and encode three nativejson-benchmark documents with the built-in"
        .. " JSON module.", run = json_group.group},
    {id = "io", title = "Files and processes", about = "Whole-file reads and writes, a large directory listing and"
        .. " process spawning.", run = io_group},
}

local function group_ids(): {string}
    local ids: {string} = {}
    for _, group in GROUPS do
        table.insert(ids, group.id)
    end
    return ids
end

local OPTIONS: {command.Option} = {
    {name = "fino", kind = "label", many = true, value = "LABEL=PATH",
        help = "a Fino binary to measure; repeat to compare builds"},
    {name = "baseline", kind = "text", value = "LABEL",
        help = "the --fino column that is a reference build, not the build under test; only this column gets the known"
            .. " failures manifest.json lists for `baseline-fino`"},
    {name = "out", kind = "text", value = "OUT", help = "directory for results.json and index.html"},
    {name = "cache", kind = "text", value = "CACHE", help = "where downloads are kept between runs"},
    {name = "quick", kind = "flag", help = "smoke test: one short run per cell"},
    {name = "only", kind = "list", value = "GROUPS", help = `comma-separated groups: {table.concat(group_ids(), ",")}`},
    {name = "runtimes", kind = "list", value = "IDS", help = "comma-separated pinned runtimes to include (default: all)"},
    {name = "offline", kind = "flag", help = "use the cache only; never download"},
    {name = "render", kind = "text", value = "RESULTS", help = "only rebuild index.html from a results.json"},
    {name = "keep-work", kind = "flag", help = "keep the scratch directory (logs, staged programs)"},
    {name = "upstream-filter", kind = "text", value = "REGEX",
        help = "only run upstream bench programs whose path matches"},
    -- Run counts and durations. The defaults are the full run's; --quick lowers them.
    {name = "reps", kind = "integer", help = "launches per cell for single-program rows"},
    {name = "start-rounds", kind = "integer"},
    {name = "start-runs", kind = "integer"},
    {name = "start-warmup", kind = "integer"},
    {name = "http-seconds", kind = "integer"},
    {name = "http-warmup-seconds", kind = "integer"},
    {name = "http-runs", kind = "integer"},
    {name = "http-connections", kind = "integers", value = "N,N"},
    {name = "task-reps", kind = "integer"},
    {name = "task-timeout", kind = "number", value = "SECONDS"},
    {name = "timeout", kind = "number", value = "SECONDS"},
    {name = "bench-launches", kind = "integer"},
    {name = "bench-inner-runs", kind = "integer"},
    {name = "bench-timeout", kind = "number", value = "SECONDS"},
    {name = "json-iterations", kind = "integer"},
}

-- Rebuild index.html from a results.json.
local function render(ctx: system.Context, source: string, out: string): number
    local results = command.read_input(ctx, source)
    if results == nil then
        return 2
    elseif results.schema ~= results_file.SCHEMA then
        launch.log(ctx, `{source} has schema {results.schema}; this version reads schema {results_file.SCHEMA}.`
            .. " Measure again to get a page.")
        return 2
    end
    fs.mkdir(ctx, out, {parents = true})
    fs.write(ctx, `{out}/index.html`, page.render(results))
    launch.log(ctx, `wrote {out}/index.html`)
    return 0
end

-- The members of `wanted` that are not `known`, sorted.
local function unknown(wanted: {string}, known: (string) -> boolean): {string}
    local found: {string} = {}
    for _, name in wanted do
        if not known(name) and not table.find(found, name) then
            table.insert(found, name)
        end
    end
    table.sort(found)
    return found
end

-- What makes a run pointless before it starts.
local function plan_problems(manifest: types.Manifest, groups: {string}, selection: runtimes.Selection): {string}
    local groups_known = group_ids()
    local wrong = unknown(groups, function(id) return table.find(groups_known, id) ~= nil end)
    if #wrong > 0 then
        return {`unknown group(s): {table.concat(wrong, ", ")}`}
    end
    wrong = unknown(selection.runtimes or {}, function(id) return manifest.runtimes[id] ~= nil end)
    if #wrong > 0 then
        return {`unknown runtime(s): {table.concat(wrong, ", ")}`}
    end
    if selection.baseline ~= nil then
        local labels: {string} = {}
        for _, given in selection.fino do
            table.insert(labels, given.label)
        end
        if not table.find(labels, selection.baseline) then
            return {`--baseline {selection.baseline}: no --fino column has that label`}
        end
    end
    local problems: {string} = {}
    for _, problem in manifest_rules.problems(manifest) do
        table.insert(problems, `manifest.json: {problem}`)
    end
    return problems
end

-- Run the selected groups. One that stops early leaves the others' rows.
local function run_groups(run: measure.Run, groups: {Group})
    for _, group in groups do
        launch.log(run.ctx, `group {group.id}: {group.title}`)
        local began = os.clock()
        local ok, failure = system.try(run.ctx, group.run, run)
        if not ok then
            io.write_error_line(run.ctx, tostring(failure))
            table.insert(run.problems, `group {group.id} stopped early: {text.failure_message(failure)}`)
        end
        launch.log(run.ctx, string.format("group %s took %.0f s", group.id, os.clock() - began))
    end
end

export type Plan = {
    settings: types.Settings,
    manifest: types.Manifest,
    selection: runtimes.Selection,
    groups: {Group}, -- the ones to run, in the order of the page
    asked: {string}, -- their ids, as asked for
    out: string,
    cache: string,
    offline: boolean,
    keep_work: boolean,
    upstream_filter: string?,
}

-- Measure, write the results and return the status.
local function measure_all(ctx: system.Context, scope: task.Scope, plan: Plan): number
    local function log(message: string)
        launch.log(ctx, message)
    end
    local machine = results_file.machine_info(ctx)
    local started = os.time()
    system.raise_open_file_limit(ctx)
    local watchman = guard.start(ctx, scope)
    local stale = fetch.clean_stale(ctx, plan.cache)
    if stale > 0 then
        log(`removed {text.plural(stale, "leftover")} of an interrupted run from the cache`)
    end
    local cache: fetch.Cache = {
        ctx = ctx, directory = plan.cache, offline = plan.offline, log = log, protect = watchman.protect,
    }
    local present, described = runtimes.resolve(cache, plan.manifest, plan.selection)
    if #present == 0 then
        log("no runtime is present; nothing to measure")
        return 1
    end
    if #plan.selection.fino == 0 then
        log("no --fino binary given: the scoreboard will have no Fino column")
    end

    -- An interrupted run leaves `--out` as it was, so a directory that does not
    -- exist yet is made only when there are results to put into it.
    local work = `{plan.out}/work-{os.time()}-{system.process_id(ctx)}`
    if plan.keep_work then
        fs.mkdir(ctx, work, {parents = true})
    else
        local parent = if system.is_directory(ctx, plan.out) then plan.out else plan.out:match("^(.*)/") or "/"
        fs.mkdir(ctx, parent, {parents = true})
        work = fs.temp_dir(ctx, scope, parent)
        watchman.protect(work)
    end
    local run: measure.Run = {
        ctx = ctx, launcher = {ctx = ctx, scrub = {`{work}/`, `{HERE}/`}, guard = watchman}, settings = plan.settings,
        runtimes = present, manifest = plan.manifest, cache = cache, work = work,
        stage = runtimes.stage_programs(ctx, `{HERE}/programs`, work, described), support = `{HERE}/support`,
        load = load.new(load.readings(ctx)), upstream_filter = plan.upstream_filter,
        unsupported = json.decode(fs.read(ctx, `{HERE}/programs/unsupported.json`)),
        rows = {}, notes = {}, problems = runtimes.missing(described), task_yields = {}, json_strictness = {},
    }
    for _, runtime in present do
        -- Ask each runtime which language version it embeds.
        local script = runtimes.find_program(ctx, runtime, run.stage, "probe")
        if script ~= nil then
            local probe = runtimes.run(run.launcher, runtime, script, {}, plan.settings.timeout, run.stage)
            runtime.info.embeds = ((probe.values.version or ""):gsub("_", " "))
            if probe.status ~= "ok" then
                table.insert(run.problems, `{runtime.id}: the version probe {probe.status}: {probe.reason}`)
            end
        end
    end
    run_groups(run, plan.groups)

    local finished_rows: {types.Row} = {}
    for _, row in run.rows do
        table.insert(finished_rows,
            rows.finish(row, present, plan.manifest.expected_failures or {}, machine.cores))
    end
    local found = results_file.findings(finished_rows, present)
    local failures = found.failures
    for _, more in {run.problems, runtimes.changed_binaries(ctx, present)} do
        table.move(more, 1, #more, #failures + 1, failures)
    end
    load.sample(run.load)
    results_file.record_load(machine, found, run.load, system.load_averages(ctx))

    local order: {string} = {}
    for _, runtime in present do
        table.insert(order, runtime.id)
    end
    local groups: {{id: string, title: string, about: string}} = {}
    for _, group in plan.groups do
        table.insert(groups, {id = group.id, title = group.title, about = group.about})
    end
    local finished = os.time()
    local results: types.Results = {
        schema = results_file.SCHEMA,
        generated_at = os.date("!%Y-%m-%dT%H:%M:%SZ", finished),
        duration_seconds = finished - started,
        mode = if plan.settings.quick then "quick" else "full",
        settings = plan.settings,
        groups_run = plan.asked,
        machine = machine,
        runtimes = described,
        groups = groups,
        rows = finished_rows,
        luau_bench = run.suite,
        references = plan.manifest.references,
        held_back_rule = plan.manifest.held_back,
        notes = run.notes,
        task_yields = json.ordered(run.task_yields, order),
        task_yield_rule = yields.RULE,
        json_strictness = json.ordered(run.json_strictness, json_group.DOCUMENTS),
        http_error_limit = http.ERROR_LIMIT,
        unexpected_failures = failures,
        problem_cells = found.cells,
    }
    local encoded, shown = results_file.encode(results), page.render(results)
    system.check_interrupt(ctx)
    fs.mkdir(ctx, plan.out, {parents = true})
    fs.write(ctx, `{plan.out}/results.json`, encoded)
    fs.write(ctx, `{plan.out}/index.html`, shown)
    log(`wrote {plan.out}/results.json and {plan.out}/index.html`)
    io.write_line(ctx, words.text_table(results))
    if #failures > 0 then
        log(`{text.plural(#failures, "problem")} (unavailable columns, failures and timeouts that manifest.json does not list for a`
            .. " pinned runtime or the baseline, and listed failures that did not happen):")
        for _, failure in failures do
            log(`  {failure}`)
        end
        return 1
    end
    return 0
end

-- Check a plan and carry it out.
local function carry_out(ctx: system.Context, plan: Plan): number
    local problems = plan_problems(plan.manifest, plan.asked, plan.selection)
    if #problems > 0 then
        for _, problem in problems do
            launch.log(ctx, problem)
        end
        return 2
    end
    local status = 1
    task.scope(ctx, function(scope)
        status = measure_all(ctx, scope, plan)
        scope.cancel()
    end)
    return status
end

local function run(ctx: system.Context, parsed: command.Parsed): number
    local given = parsed.values
    local out = system.absolute(ctx, given.out or `{HERE}/out`)
    if given.render ~= nil then
        return render(ctx, given.render, out)
    end
    local asked: {string} = given.only or group_ids()
    local groups: {Group} = {}
    for _, group in GROUPS do
        if table.find(asked, group.id) then
            table.insert(groups, group)
        end
    end
    local manifest: types.Manifest? = command.read_input(ctx, `{HERE}/manifest.json`)
    if manifest == nil then
        return 2
    end
    return carry_out(ctx, {
        settings = results_file.settings_from(given),
        manifest = manifest,
        selection = {fino = given.fino or {}, baseline = given.baseline, runtimes = given.runtimes},
        groups = groups,
        asked = asked,
        out = out,
        cache = system.absolute(ctx, given.cache or `{HERE}/.cache`),
        offline = given.offline == true,
        keep_work = given.keep_work == true,
        upstream_filter = given.upstream_filter,
    })
end

local SCOREBOARD: command.Command = {
    usage = "fino bench/scoreboard/scoreboard.luau [--fino LABEL=PATH]... [options]",
    about = "Build the Fino scoreboard: one table of Luau runtimes, measured head to head.",
    options = OPTIONS,
    operands = 0,
    run = run,
}

return {GROUPS = GROUPS, carry_out = carry_out, command = SCOREBOARD, main = command.main_of(SCOREBOARD)}
