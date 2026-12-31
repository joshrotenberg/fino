--!strict
-- results.json: what a run adds up to, and the order its records are written in.
local json = require("./ordered-json")
local load = require("./load")
local manifest = require("./manifest")
local system = require("./system")
local text = require("./text")
local types = require("./types")

local SCHEMA = 4 -- the version of results.json; the page reads only its own

local ROW_KEYS = {
    "id", "group", "title", "unit", "better", "detail", "cells", "leader?", "leaders", "leader_overall?", "within_noise?",
}
local CELL_KEYS = {
    "status", "reason", "n", "median", "min", "max", "low", "high", "samples", "p50_seconds", "p99_seconds",
    "server_rss_bytes", "socket_errors", "responses", "socket_error_rate", "programs_compared", "programs_missed",
    "programs_passed", "programs_failed", "note", "load", "expected", "expected_differs", "stale_expectation",
    "vs_first", "within_5pct", "within_noise_of_first",
}
-- A cell whose distance in noise is not known says so.
local UNSURE_CELL_KEYS = table.clone(CELL_KEYS)
UNSURE_CELL_KEYS[#UNSURE_CELL_KEYS] = "within_noise_of_first?"

local MACHINE_KEYS = {
    "kernel", "system", "architecture", "cores", "load_average_at_start", "fino", "cpu", "memory_bytes", "hyperfine",
    "wrk", "load_average_at_end", "load_average_max", "load_samples", "others_cores_max?", "busy_cells", "busy_share",
    "busy",
}
local SETTING_KEYS = {
    "quick", "reps", "start_rounds", "start_runs", "start_warmup", "rss_runs", "http_seconds", "http_warmup_seconds",
    "http_runs", "http_connections", "http_threads", "task_reps", "task_timeout", "timeout", "bench_launches",
    "bench_inner_runs", "bench_timeout", "json_iterations",
}
local RESULT_KEYS = {
    "schema", "generated_at", "duration_seconds", "mode", "settings", "groups_run", "machine", "runtimes", "groups",
    "rows", "luau_bench?", "references", "held_back_rule", "notes", "task_yields", "task_yield_rule",
    "json_strictness", "http_error_limit", "unexpected_failures", "problem_cells",
}

local function full_settings(): types.Settings
    return {
        quick = false, reps = 7, start_rounds = 10, start_runs = 20, start_warmup = 20, rss_runs = 9, http_seconds = 15,
        http_warmup_seconds = 2, http_runs = 5, http_connections = {8, 64, 1024}, http_threads = 2, task_reps = 5,
        task_timeout = 120, timeout = 120, bench_launches = 3, bench_inner_runs = 5, bench_timeout = 300,
        json_iterations = 5,
    }
end

-- `--quick`. The limit of the tasks rows is the full run's.
local function smoke_settings(): types.Settings
    return {
        quick = true, reps = 1, start_rounds = 1, start_runs = 10, start_warmup = 3, rss_runs = 3, http_seconds = 2,
        http_warmup_seconds = 0, http_runs = 1, http_connections = {8, 64, 1024}, http_threads = 2, task_reps = 1,
        task_timeout = 120, timeout = 60, bench_launches = 1, bench_inner_runs = 1, bench_timeout = 30,
        json_iterations = 1,
    }
end

-- The settings of a run: the full or the quick ones, with the values given on
-- the command line in their place.
local function settings_from(values: {[string]: any}): types.Settings
    local settings = if values.quick then smoke_settings() else full_settings()
    for _, name in SETTING_KEYS do
        if name ~= "quick" and values[name] ~= nil then
            (settings :: any)[name] = values[name]
        end
    end
    return json.ordered(settings, SETTING_KEYS)
end

-- What the machine is, before anything is measured.
local function machine_info(ctx: system.Context): types.Machine
    local averages = system.load_averages(ctx)
    local machine: types.Machine = {
        kernel = text.trim(system.capture(ctx, {"uname", "-r"})),
        system = text.trim(system.capture(ctx, {"uname", "-srm"})),
        architecture = text.trim(system.capture(ctx, {"uname", "-m"})),
        cores = system.cores(ctx), load_average_at_start = averages, load_average_at_end = averages,
        load_average_max = averages[1], load_samples = 0, busy_cells = 0, busy_share = load.BUSY_SHARE, busy = false,
    }
    local cpu = (system.read_if_present(ctx, "/proc/cpuinfo") or ""):match("model name[^:\n]*:([^\n]*)")
    machine.cpu = if cpu then text.trim(cpu) else nil
    local kilobytes = tonumber((system.read_if_present(ctx, "/proc/meminfo") or ""):match("MemTotal:%s*(%d+)") or "")
    machine.memory_bytes = if kilobytes then kilobytes * 1024 else nil
    local function version(command: string, flag: string): string
        return text.first_line(ctx.process.run({"/bin/sh", "-c", 'exec "$@" 2>&1', "sh", command, flag}).stdout or "")
    end
    machine.fino = version(system.own_binary(ctx), "--version")
    local hyperfine, wrk = system.which(ctx, "hyperfine"), system.which(ctx, "wrk")
    machine.hyperfine = if hyperfine then version(hyperfine, "--version") else nil
    machine.wrk = if wrk then version(wrk, "-v") else nil
    return json.ordered(machine, MACHINE_KEYS)
end

export type Findings = {
    failures: {string}, -- one line for each problem
    cells: {types.ProblemCell}, -- the problems that are one cell, for known_main.luau
    busy_cells: number,
    others_cores_max: number?,
}

-- Collect the problems of the finished rows, and how busy the machine was.
local function findings(rows: {types.Row}, runtimes: {types.Runtime}): Findings
    local roles: {[string]: types.Role} = {}
    for _, runtime in runtimes do
        roles[runtime.id] = runtime.role
    end
    local found: Findings = {failures = {}, cells = {}, busy_cells = 0}
    for _, row in rows do
        for _, id in json.keys(row.cells) do
            local cell = row.cells[id]
            local problem = manifest.cell_problem(cell :: any, roles[id])
            if problem ~= nil then
                table.insert(found.failures, `{row.id} / {id}: {problem}`)
                table.insert(found.cells, {row = row.id, runtime = id, status = cell.status, problem = problem})
            end
            if cell.load ~= nil then
                found.busy_cells += if cell.load.busy then 1 else 0
                if cell.load.others_cores ~= nil then
                    found.others_cores_max = math.max(found.others_cores_max or 0, cell.load.others_cores)
                end
            end
        end
    end
    return found
end

-- Add what the run saw of the machine's load.
local function record_load(machine: types.Machine, found: Findings, watcher: load.Watcher, at_end: {number})
    machine.load_average_at_end = at_end
    machine.load_average_max = watcher.load_average_max
    machine.load_samples = watcher.samples
    machine.others_cores_max = found.others_cores_max
    machine.busy_cells = found.busy_cells
    machine.busy = found.busy_cells > 0 or watcher.load_average_max > machine.cores
end

-- The text of results.json.
local function encode(results: types.Results): string
    for _, row in results.rows do
        json.ordered(row, ROW_KEYS)
        json.array(row.leaders)
        for id, cell in row.cells do
            local unsure = cell.status == "ok" and row.leader ~= nil and not table.find(row.leaders, id)
            json.ordered(cell, if unsure then UNSURE_CELL_KEYS else CELL_KEYS)
            if cell.load ~= nil then
                json.ordered(cell.load, {"load_average_max", "others_cores?", "busy"})
            end
        end
    end
    for _, choice in results.task_yields do
        json.ordered(choice, {"name", "code", "lone_yield_seconds?", "zero_delay", "note"})
    end
    for _, strictness in results.json_strictness do
        json.ordered(strictness, {"integers", "measured_sha256", "accepts", "rejects"})
    end
    for _, group in results.groups do
        json.ordered(group, {"id", "title", "about"})
    end
    for _, cell in results.problem_cells do
        json.ordered(cell, {"row", "runtime", "status", "problem"})
    end
    for _, list in {results.notes, results.unexpected_failures, results.problem_cells, results.rows} :: {any} do
        json.array(list)
    end
    return json.encode(json.ordered(results, RESULT_KEYS), 1) .. "\n"
end

return {
    SCHEMA = SCHEMA, settings_from = settings_from, machine_info = machine_info, findings = findings,
    record_load = record_load, encode = encode,
}
