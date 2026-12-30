--!strict
-- The exit status and the results of the whole command. The runtimes are
-- shell scripts: two Fino columns, and a `lune` and a `zune` in a made-up
-- cache. Most tests replace the row groups by one that gives fixed outcomes;
-- the last ones run the command itself as a child process.
local command = require("../lib/command")
local fetch = require("../lib/fetch")
local fs = require("@fino/fs")
local http = require("../lib/groups/http")
local json = require("../lib/ordered-json")
local measure = require("../lib/measure")
local process = require("@fino/process")
local results_file = require("../lib/results")
local rows = require("../lib/rows")
local runtimes = require("../lib/runtimes")
local scoreboard = require("../scoreboard")
local support = require("./support")
local system = require("../lib/system")
local test = require("@fino/test")
local types = require("../lib/types")

local same, contains, samples, outcome = support.same, support.contains, support.samples, support.outcome

local ENTRIES: {types.Expectation} = {
    {row = "tasks-1000000", runtime = "baseline-fino", status = "timeout", match = "no result within",
        reason = "quadratic scheduler"},
    {row = "tasks-1000000", runtime = "lune", status = "failed", match = "out of Lua stack",
        reason = "Lune runs out of stack"},
}
local TIMEOUT = outcome("timeout", "no result within 120 s")

type Outcomes = {[string]: support.Outcome}

-- Every column does what the manifest expects, with changes.
local function good(changes: Outcomes?): Outcomes
    local result: Outcomes = {
        ["fino-main"] = TIMEOUT, ["fino-candidate"] = samples(1.5, 1.6), lune = outcome("failed", "out of Lua stack"),
        zune = samples(1.4, 1.5),
    }
    for id, changed in changes or {} do
        result[id] = changed
    end
    return result
end

local function executable(ctx: system.Context, file: string, source: string)
    fs.write(ctx, file, `#!/bin/sh\n{source}\n`)
    system.capture(ctx, {"chmod", "755", file})
end

-- Put a runtime into the cache that is a shell script, and return its pin.
local function pin(ctx: system.Context, cache: string, id: string, source: string): types.RuntimeSpec
    local spec: types.RuntimeSpec = {
        name = id, version = "1", role = "contender", family = "luau", command = {"{bin}", "{script}"},
        asset = {url = `https://example.invalid/{id}.zip`, sha256 = id:rep(16):sub(1, 64), archive = "zip", binary = id},
    }
    fs.mkdir(ctx, `{cache}/runtimes/{id}/partial`, {parents = true})
    executable(ctx, `{cache}/runtimes/{id}/partial/{id}`, source)
    fetch.publish_tree(ctx, `{cache}/runtimes/{id}/partial`, fetch.runtime_root(cache, id, spec.asset :: types.Asset))
    return spec
end

type Options = {
    baseline: string?,
    entries: {types.Expectation}?,
    judge: ((types.Cell) -> ())?,
    group: ((measure.Run) -> ())?,
    asked: {string}?,
    runtimes: {string}?,
}
type Ended = {status: number, results: types.Results?, log: string}

-- Carry out a run with one row, whose outcomes are given.
local function run(real: any, outcomes: Outcomes, given: Options?): Ended
    local options: Options = given or {}
    local ctx, lines = support.quiet(real)
    local ended: Ended = {status = -1, log = ""}
    support.with_directory(ctx, function(directory)
        local cache, out = `{directory}/cache`, `{directory}/out`
        executable(ctx, `{directory}/a`, "echo version=Luau_a")
        executable(ctx, `{directory}/b`, "echo version=Luau_b")
        local shipped: types.Manifest = support.read_json(ctx, "manifest.json")
        shipped.runtimes = json.ordered({
            lune = pin(ctx, cache, "lune", "echo version=1"), zune = pin(ctx, cache, "zune", "echo version=1"),
        } :: {[string]: types.RuntimeSpec}, {"lune", "zune"})
        shipped.expected_failures = options.entries or ENTRIES
        local function fixed(measured: measure.Run)
            local row = measure.add_row(measured, rows.new("tasks-1000000", "tasks", "Spawn 1,000,000 tasks", "s", "lower"))
            row.judge = options.judge
            support.feed(row, {"fino-main", "fino-candidate", "lune", "zune"}, outcomes)
        end
        ended.status = scoreboard.carry_out(ctx, {
            settings = results_file.settings_from({quick = true}),
            manifest = shipped,
            selection = {
                fino = {{label = "main", path = `{directory}/a`}, {label = "candidate", path = `{directory}/b`}},
                baseline = options.baseline, runtimes = options.runtimes,
            },
            groups = {{id = "tasks", title = "Tasks", about = "about", run = options.group or fixed}},
            asked = options.asked or {"tasks"},
            out = out, cache = cache, offline = true, keep_work = false,
        })
        if system.exists(ctx, `{out}/results.json`) then
            ended.results = json.decode(fs.read(ctx, `{out}/results.json`))
            contains(fs.read(ctx, `{out}/index.html`), "<title>Luau runtime scoreboard</title>")
            same(support.names_in(ctx, out), {"index.html", "results.json"}) -- no scratch directory is left
        end
    end)
    ended.log = table.concat(lines, "\n")
    return ended
end

local function failures(ended: Ended): {string}
    return (assert(ended.results, "there is no results.json")).unexpected_failures
end

-- Run the command as a person does, and return its status and all it printed.
local function fino(ctx: system.Context, ...: string): (number, string)
    local result = process.shell(ctx, 'exec "$@" 2>&1', {system.own_binary(ctx), `{support.HERE}/scoreboard.luau`, ...})
    return result.status, result.stdout or ""
end

return {
    ["known failures of the baseline and a rival exit zero"] = function(ctx)
        local ended = run(ctx, good(), {baseline = "main"})
        test.equal(ended.status, 0)
        test.equal(#failures(ended), 0)
        local results = assert(ended.results)
        test.equal(results.rows[1].cells["fino-main"].expected, "quadratic scheduler")
        same(results.rows[1].leaders, {"zune"})
        test.equal(results.schema, 4)
        test.equal(results.runtimes[1].embeds, "Luau a")
        test.equal(results.runtimes[1].baseline, true)
        test.equal(results.runtimes[2].baseline, false)
    end,

    ["without a baseline every Fino column is under test"] = function(ctx)
        local ended = run(ctx, good())
        test.equal(ended.status, 1)
        same(failures(ended), {"tasks-1000000 / fino-main: timeout: no result within 120 s"})
        contains(ended.log, "1 problem")
        same(assert(ended.results).problem_cells, {{
            row = "tasks-1000000", runtime = "fino-main", status = "timeout", problem = "timeout: no result within 120 s",
        }})
    end,

    ["a candidate is never excused"] = function(ctx)
        local late = good({["fino-candidate"] = TIMEOUT})
        local ended = run(ctx, late, {baseline = "main"})
        test.equal(ended.status, 1)
        same(failures(ended), {"tasks-1000000 / fino-candidate: timeout: no result within 120 s"})
        -- Whatever the manifest says: an entry that names a Fino column under test stops the run.
        ended = run(ctx, late, {baseline = "main", entries = {
            ENTRIES[1], ENTRIES[2], {row = "tasks-1000000", runtime = "fino", status = "timeout", reason = "x"},
        }})
        test.equal(ended.status, 2)
        test.equal(ended.results, nil)
        contains(ended.log, "never excused")
    end,

    ["an unlisted failure of a rival exits one"] = function(ctx)
        local ended = run(ctx, good({zune = outcome("failed", "exit 1")}), {baseline = "main"})
        test.equal(ended.status, 1)
        same(failures(ended), {"tasks-1000000 / zune: failed: exit 1"})
    end,

    ["a listed failure with another outcome exits one"] = function(ctx)
        test.equal(run(ctx, good({lune = TIMEOUT}), {baseline = "main"}).status, 1)
    end,

    ["a stale entry exits one"] = function(ctx)
        for _, changes in {{lune = samples(2, 2.1)}, {["fino-main"] = samples(9, 9.1)}} :: {Outcomes} do
            local ended = run(ctx, good(changes), {baseline = "main"})
            test.equal(ended.status, 1)
            test.equal(#failures(ended), 1)
            contains(failures(ended)[1], "but it did not happen; remove the entry")
        end
    end,

    ["socket errors over the limit"] = function(ctx)
        local clean = samples({rate = 1000, errors = 0, responses = 1000} :: any)
        local noisy = samples({rate = 1000, errors = 50, responses = 950} :: any)
        local options: Options = {entries = {}, judge = http.judge_socket_errors}
        local ended = run(ctx, {["fino-candidate"] = clean, lune = noisy}, options)
        test.equal(ended.status, 0) -- a rival's errors cost it the rank, not the run
        test.equal(assert(ended.results).rows[1].cells.lune.status, "unranked")
        ended = run(ctx, {["fino-candidate"] = noisy, lune = clean}, options)
        test.equal(ended.status, 1)
        contains(failures(ended)[1], "tasks-1000000 / fino-candidate: not ranked: 50 socket errors")
    end,

    ["a group that raises exits one"] = function(ctx)
        local ended = run(ctx, {}, {entries = {}, group = function()
            error("wrk went away", 0)
        end})
        test.equal(ended.status, 1)
        same(failures(ended), {"group tasks stopped early: wrk went away"})
    end,

    ["a Fino binary replaced during the run exits one"] = function(ctx)
        local ended = run(ctx, {}, {entries = {}, group = function(measured)
            local row = measure.add_row(measured, rows.new("tasks-1000000", "tasks", "Tasks", "s", "lower"))
            support.feed(row, {"fino-candidate", "lune"}, {["fino-candidate"] = samples(1, 1.1), lune = samples(2, 2.1)})
            fs.write(measured.ctx, measured.runtimes[2].binary, "#!/bin/sh\necho second build\n")
        end})
        test.equal(ended.status, 1)
        test.equal(#failures(ended), 1)
        contains(failures(ended)[1], "fino-candidate: ")
        contains(failures(ended)[1], "/b changed during the run")
    end,

    ["changed binaries"] = function(ctx)
        support.with_directory(ctx, function(directory)
            local column = support.column("fino-candidate", "fino")
            column.binary = `{directory}/fino`
            fs.write(ctx, column.binary, "first build")
            column.info.binary_sha256 = system.sha256_file(ctx, column.binary)
            column.info.source = {path = "target/release/fino"}
            local columns = {column, support.column("lune")}
            test.equal(#runtimes.changed_binaries(ctx, columns), 0)
            fs.write(ctx, column.binary, "second build")
            local changed = runtimes.changed_binaries(ctx, columns)
            test.equal(#changed, 1)
            contains(changed[1], "fino-candidate: target/release/fino changed during the run")
            fs.remove_file(ctx, column.binary) -- in the middle of a build: the file is gone
            test.equal(#runtimes.changed_binaries(ctx, columns), 1)
        end)
    end,

    ["arguments that name nothing write nothing"] = function(ctx)
        for _, options in {{baseline = "elsewhere"}, {asked = {"nonsense"}}, {runtimes = {"nonsense"}}} :: {Options} do
            local ended = run(ctx, good(), options)
            test.equal(ended.status, 2)
            test.equal(ended.results, nil)
        end
    end,

    ["--render refuses another schema"] = function(real)
        local ctx = support.quiet(real)
        support.with_directory(ctx, function(directory)
            local argv = {"--render", `{directory}/results.json`, "--out", `{directory}/out`}
            fs.write(ctx, argv[2], json.encode({schema = results_file.SCHEMA - 1}, 1))
            test.equal(command.status_of(scoreboard.command, ctx, argv), 2)
            test.equal(system.exists(ctx, `{directory}/out/index.html`), false)
        end)
    end,

    -- Most of the harness runs only with real runtimes. The checker at least
    -- finds a name that does not exist or a value of the wrong type. It
    -- follows `require`, so the three commands cover every module.
    ["the commands pass fino check"] = function(ctx)
        for _, name in {"scoreboard", "yield_candidates", "known_main"} do
            local file = `{support.HERE}/{name}.luau`
            test.equal(process.shell(ctx, 'exec "$@" 2>&1', {system.own_binary(ctx), "check", file}).stdout, "")
        end
    end,

    -- A script has one status for every error, so the process ends with 1
    -- where the command's own status is 2.
    ["the process exits non-zero when the arguments are wrong"] = function(ctx)
        support.with_directory(ctx, function(directory)
            for _, arguments in {{"--nonsense"}, {"--only", "nonsense"}, {"--fino", "x"}, {"--baseline", "elsewhere"}} do
                table.insert(arguments, "--out")
                table.insert(arguments, `{directory}/out`)
                local status, printed = fino(ctx, table.unpack(arguments))
                test.equal(status, 1)
                contains(printed, "exit status 2")
            end
            test.equal(system.exists(ctx, `{directory}/out/results.json`), false)
            local status, printed = fino(ctx, "--help")
            test.equal(status, 0)
            for _, option in scoreboard.command.options do
                contains(printed, `--{option.name}`)
            end
        end)
    end,

    -- The real command and its real tasks group, with one Fino column that is
    -- a shell script and no pinned runtime.
    ["the process measures, writes its files and exits with the verdict"] = function(ctx)
        support.with_directory(ctx, function(directory)
            local answers = "case $2 in 3) echo done=3 order=a1,a2,a3,b1,b2,b3,c1,c2,c3 ;;"
                .. " timer) echo yields=88164 loop_seconds=0.2 timer_seconds=0.007 ;;"
                .. " *) echo done=$2 seconds=0.25 ;; esac"
            local function measured(source: string): (number, types.Results)
                executable(ctx, `{directory}/fake`, source)
                local status, printed = fino(ctx, "--fino", `a={directory}/fake`, "--only", "tasks", "--runtimes", "lune",
                    "--offline", "--cache", `{directory}/cache`, "--out", `{directory}/out`, "--quick")
                contains(printed, "lune is unavailable: not in the cache")
                same(support.names_in(ctx, `{directory}/out`), {"index.html", "results.json"})
                return status, json.decode(fs.read(ctx, `{directory}/out/results.json`))
            end
            local status, results = measured(answers)
            test.equal(status, 0)
            test.equal(#results.rows, 2)
            test.equal(results.rows[1].cells["fino-a"].median, 0.25)
            test.equal(results.rows[1].leader, "fino-a")
            test.equal((fino(ctx, "--render", `{directory}/out/results.json`, "--out", `{directory}/again`)), 0)
            test.equal(fs.read(ctx, `{directory}/again/index.html`), fs.read(ctx, `{directory}/out/index.html`))
            status, results = measured(`[ "$2" = 1000000 ] && exit 7\n{answers}`)
            test.equal(status, 1)
            same(results.unexpected_failures, {"tasks-1000000 / fino-a: failed: exit 7: "})
        end)
    end,
}
