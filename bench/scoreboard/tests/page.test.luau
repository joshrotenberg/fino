--!strict
-- The page and the text table for a made-up results.json: who is marked first,
-- and how a cell without a rank looks. No snapshot is compared.
local http = require("../lib/groups/http")
local json = require("../lib/ordered-json")
local load = require("../lib/load")
local page = require("../lib/page")
local results_file = require("../lib/results")
local rows = require("../lib/rows")
local support = require("./support")
local test = require("@fino/test")
local types = require("../lib/types")
local words = require("../lib/words")
local yields = require("../lib/yields")

local contains, lacks, samples, outcome = support.contains, support.lacks, support.samples, support.outcome
local IDS = {"fino-main", "fino-candidate", "lune", "zune", "luau"}

-- --------------------------------------------------------------------------
-- Reading a page

type Cell = {classes: {string}, text: string}
type Table = {{Cell}}

local ENTITIES = {["&amp;"] = "&", ["&lt;"] = "<", ["&gt;"] = ">", ["&quot;"] = '"', ["&#x27;"] = "'"}

-- Every table of a page: per row, per cell, the classes and the text.
local function tables_of(html: string): {Table}
    local tables: {Table} = {}
    local cell: Cell? = nil
    for tag, after in html:gmatch("<([^>]+)>([^<]*)") do
        local content = after or ""
        local name = tag:match("^/?%w+")
        local latest = tables[#tables]
        if name == "table" then
            tables[#tables + 1] = {}
        elseif name == "tr" and latest ~= nil then
            latest[#latest + 1] = {}
        elseif (name == "td" or name == "th") and latest ~= nil and #latest > 0 then
            local new: Cell = {classes = (tag:match('class="([^"]*)"') or ""):split(" "), text = ""}
            table.insert(latest[#latest], new)
            cell = new
        elseif name == "/td" or name == "/th" then
            cell = nil
        end
        if cell ~= nil then
            local text = (cell.text .. content .. " "):gsub("&#?%w+;", ENTITIES)
            cell.text = (text:gsub("%s+", " "))
        end
    end
    return tables
end

-- The cell of the scoreboard whose row title starts with `title`.
local function cell_of(html: string, title: string, id: string): Cell
    for _, cells in tables_of(html)[1] do
        if #cells == #IDS + 1 and support.starts_with(cells[1].text, title) then
            return cells[assert(table.find(IDS, id)) + 1]
        end
    end
    error(`no row starts with {title}`)
end

local function has(cell: Cell, class: string): boolean
    return table.find(cell.classes, class) ~= nil
end

-- --------------------------------------------------------------------------
-- A results.json

local function hits(rate: number, errors: number): support.Outcome
    return samples({rate = rate, errors = errors, responses = 10_000 - errors} :: any)
end

local function make(ctx: any, busy: boolean?): types.Results
    local columns = {
        support.column("fino-main", "fino", true), support.column("fino-candidate", "fino"), support.column("lune"),
        support.column("zune"), support.column("luau", "reference"),
    }
    for _, column in columns do
        local name = column.id:gsub("^%l", string.upper)
        column.info.name = if column.role == "fino" then "Fino" else name
        column.info.label = column.id:gsub("^fino%-", "")
        column.info.baseline = column.baseline
        column.info.version = "1"
    end
    local entries: {types.Expectation} = {
        {row = "tasks-1000000", runtime = "baseline-fino", status = "timeout", reason = "quadratic scheduler"},
        {row = "tasks-16000", runtime = "zune", status = "failed", reason = "zune used to fail this"},
    }
    local late = outcome("timeout", "no result within 120 s")
    local finished: {types.Row} = {}
    local function add(row: rows.Collector, outcomes: {[string]: support.Outcome})
        support.feed(row, IDS, outcomes)
        table.insert(finished, rows.finish(row, columns, entries, 4))
    end

    local small = rows.new("tasks-16000", "tasks", "Spawn 16,000 tasks", "s", "lower")
    small.notes.lune = "not zero-delay: a lone task.wait() takes 1.1 ms"
    if busy then
        small.load.lune = {load_average_max = 9.5, elapsed = 10, busy = 30, own = 9} -- others used 2.1 cores
    end
    add(small, {
        ["fino-main"] = samples(50, 51), ["fino-candidate"] = samples(0.030, 0.031), lune = samples(0.070, 0.072),
        zune = samples(0.020, 0.021), luau = samples(0.010, 0.011),
    })
    add(rows.new("tasks-1000000", "tasks", "Spawn 1,000,000 tasks", "s", "lower"), {
        ["fino-main"] = late, ["fino-candidate"] = late, lune = outcome("failed", "out of Lua stack"),
        zune = samples(1.5, 1.6),
    })
    add(rows.new("vm-fib", "tasks", "fib(32)", "s", "lower"), {
        ["fino-main"] = samples(0.5, 0.5), ["fino-candidate"] = samples(0.4, 0.4), lune = samples(0.4, 0.4),
        zune = samples(0.6, 0.6),
    })
    local plaintext = rows.new("http-plaintext-1024", "tasks", "Plaintext, 1,024 connections", "req/s", "higher")
    plaintext.judge = http.judge_socket_errors
    add(plaintext, {
        ["fino-main"] = hits(1500, 0), ["fino-candidate"] = hits(9000, 0), lune = hits(32_000, 104), zune = hits(30_000, 26),
    })

    local described: {types.RuntimeInfo} = {}
    for _, column in columns do
        table.insert(described, column.info)
    end
    local found = results_file.findings(finished, columns)
    local machine: types.Machine = {
        kernel = "6", cores = 4, load_average_at_start = {0.3, 0.2, 0.1}, load_average_at_end = {0.4, 0.3, 0.2},
        load_average_max = if busy then 9.5 else 1.2, load_samples = 40, others_cores_max = if busy then 2.1 else 0.05,
        busy_cells = if busy then 1 else 0, busy_share = load.BUSY_SHARE, busy = busy == true,
    }
    return {
        schema = results_file.SCHEMA, generated_at = "2026-01-01T00:00:00Z", duration_seconds = 61, mode = "full",
        settings = results_file.settings_from({}), groups_run = {"tasks"}, machine = machine, runtimes = described,
        groups = {{id = "tasks", title = "Tasks", about = "about"}}, rows = finished,
        references = support.read_json(ctx, "manifest.json").references, held_back_rule = {prefix = "p", threshold = 51},
        notes = {}, http_error_limit = http.ERROR_LIMIT,
        task_yields = {
            lune = {name = "wait", code = "task.wait()", zero_delay = false, lone_yield_seconds = 0.0011,
                note = "not zero-delay: a lone task.wait() takes 1.1 ms"},
            zune = {name = "wait", code = "task.wait()", zero_delay = true, lone_yield_seconds = 0.000004, note = ""},
        },
        task_yield_rule = yields.RULE,
        json_strictness = {["twitter.json"] = {
            integers = 197, measured_sha256 = "8deb3a97", accepts = {"lune", "zune"},
            rejects = json.ordered({
                ["fino-main"] = "exit 1: outside the safe JSON integer range stack traceback: [C]: in ?",
                ["fino-candidate"] = "exit 1: outside the safe JSON integer range",
            } :: {[string]: string}, {"fino-main", "fino-candidate"}),
        }},
        unexpected_failures = found.failures, problem_cells = found.cells,
    }
end

return {
    ["every leader is marked, and nobody else"] = function(ctx)
        local html = page.render(make(ctx))
        local first: {[string]: {string}} = {
            ["Spawn 16,000 tasks"] = {"zune"}, ["Spawn 1,000,000 tasks"] = {"zune"},
            ["fib(32)"] = {"fino-candidate", "lune"}, Plaintext = {"zune"},
        }
        for title, leaders in first do
            for _, id in IDS do
                local cell = cell_of(html, title, id)
                local leads = table.find(leaders, id) ~= nil
                test.equal(has(cell, "first"), leads)
                -- Not the "faster than 1st" of a reference.
                test.equal(cell.text:gsub("than 1st", ""):find("1st", 1, true) ~= nil, leads)
            end
        end
        contains(cell_of(html, "fib(32)", "lune").text, "1st (tie)")
        contains(cell_of(html, "fib(32)", "fino-candidate").text, "1st (tie)")
        -- The reference is faster than the leader and is compared, but is not first.
        contains(cell_of(html, "Spawn 16,000", "luau").text, "faster than 1st")
        contains(cell_of(html, "Spawn 16,000", "fino-candidate").text, "1.49× slower")
    end,

    ["failure cells"] = function(ctx)
        local html = page.render(make(ctx))
        local candidate = cell_of(html, "Spawn 1,000,000", "fino-candidate")
        test.equal(has(candidate, "problem"), true)
        contains(candidate.text, "timeout")
        contains(candidate.text, "unexpected")
        local baseline = cell_of(html, "Spawn 1,000,000", "fino-main") -- the baseline's known timeout
        test.equal(has(baseline, "known"), true)
        test.equal(has(baseline, "problem"), false)
        contains(baseline.text, "known")
        local lune = cell_of(html, "Spawn 1,000,000", "lune") -- no entry in this test: unexpected
        test.equal(has(lune, "problem"), true)
        contains(lune.text, "failed")
        test.equal(cell_of(html, "Spawn 1,000,000", "luau").text:match("^%s*(.-)%s*$"), "n/a")
        for _, cell in {candidate, baseline, lune} do
            lacks(cell.text, "slower")
            lacks(cell.text, "1st")
            test.equal(cell.text:find("%d s%f[%W]"), nil)
        end
    end,

    ["socket errors are always shown, and an unranked cell keeps its number"] = function(ctx)
        local html = page.render(make(ctx))
        local lune = cell_of(html, "Plaintext", "lune") -- 1.04%: over the limit
        test.equal(has(lune, "unranked"), true)
        test.equal(has(lune, "first"), false)
        contains(lune.text, "32,000 req/s")
        contains(lune.text, "not ranked: socket errors 1.04%, above the 1% limit")
        for _, word in {"1st", "slower", "lower than"} do
            lacks(lune.text, word)
        end
        local zune = cell_of(html, "Plaintext", "zune") -- 0.26%: ranked, and first
        test.equal(has(zune, "first"), true)
        contains(zune.text, "socket errors 0.26%")
        contains(cell_of(html, "Plaintext", "fino-candidate").text, "socket errors 0%")
    end,

    ["a stale entry has a note and is in the banner"] = function(ctx)
        local results = make(ctx)
        local html = page.render(results)
        contains(cell_of(html, "Spawn 16,000", "zune").text, "listed as a known failure, but it did not happen")
        test.equal(#results.unexpected_failures, 3) -- the candidate's timeout, Lune's failure, the stale entry
        contains(html, "3 problems.")
        contains(html, "tasks-16000 / zune: manifest.json lists a known failure here")
    end,

    ["the baseline column and the yields"] = function(ctx)
        local html = page.render(make(ctx))
        local head = tables_of(html)[1][1]
        contains(head[2].text, "Fino (main, baseline)")
        contains(head[2].text, "not under test")
        lacks(head[3].text, "baseline")
        contains(cell_of(html, "Spawn 16,000", "lune").text, "not zero-delay: a lone task.wait() takes 1.1 ms")
        lacks(cell_of(html, "Spawn 16,000", "zune").text, "zero-delay")
        contains(html, "Lune <code>task.wait()</code> (not zero-delay: a lone task.wait() takes 1.1 ms)")
        contains(html, "Zune <code>task.wait()</code>.")
    end,

    ["the page states the yield rule once"] = function(ctx)
        local html = page.render(make(ctx))
        test.equal(select(2, html:gsub("Each runtime uses the fastest yield that lets other tasks and due timers run%.", "")), 1)
        contains(html, "a 5 ms timer")
        lacks(html, "lets all the other tasks run")
    end,

    ["the page has the strictness note"] = function(ctx)
        local html = page.render(make(ctx))
        contains(html, "<code>twitter.json</code> as published has 197 integers above 2^53 − 1")
        contains(html, "Strictness, not ranked: the published file is accepted by Lune, Zune; it is rejected by"
            .. " Fino (main, baseline) (exit 1: outside the safe JSON integer range)")
    end,

    ["a busy machine"] = function(ctx)
        lacks(page.render(make(ctx)), "Busy machine.")
        local html = page.render(make(ctx, true))
        contains(html, "Busy machine.")
        contains(html, "1 cell was measured while other processes used more than 1 core, up to 2.1")
        contains(html, "the 1-minute load average reached 9.50 on 4 cores")
        contains(cell_of(html, "Spawn 16,000", "lune").text, "busy machine: others used 2.1 cores")
        lacks(cell_of(html, "Spawn 16,000", "zune").text, "busy machine")
    end,

    ["the text table"] = function(ctx)
        local lines = words.text_table(make(ctx)):split("\n")
        local function line(title: string): string
            for _, candidate in lines do
                if support.starts_with(candidate, title) then
                    return candidate
                end
            end
            error(`no line starts with {title}`)
        end
        test.equal(select(2, line("fib(32)"):gsub("%*", "")), 2)
        contains(line("Plaintext"), "(32,000 req/s, not ranked)")
        contains(line("Plaintext"), "30,000 req/s *")
        contains(line("Spawn 1,000,000"), "timeout (known)")
        contains(line("Spawn 1,000,000"), "timeout (unexpected)")
        contains(lines[1], "Fino (main, baseline)")
    end,

    ["removed programs are listed with the runtime and the reason"] = function(ctx)
        local results = make(ctx)
        local one: types.Spread = {n = 3, median = 1, low = 1, high = 1, min = 1, max = 1}
        local why = "c.luau:7: attempt to call a nil value"
        results.luau_bench = {
            tag = "0.748", source = "https://example.invalid", directories = {}, held_back_files = 64, programs_found = 3,
            programs_standalone = 2, programs_compared = 1, benchmarks = 2, benchmarks_in_mean = 1, launches = 3,
            inner_runs = 5, reference = "luau", runtimes = {"fino-candidate", "lune", "luau"},
            not_compared = {{program = "bench/tests/c.lua", causes = {
                {runtime = "lune", known = "Lune has no getfenv", reason = why},
            }}},
            not_standalone = {["bench/tests/b.lua"] = "needs a harness"},
            failed = {["fino-candidate"] = {}, luau = {}, lune = {["bench/tests/c.lua"] = {
                status = "failed", reason = why, expected = "Lune has no getfenv",
            }}},
            results = {
                {program = "bench/tests/a.lua", name = "run", compared = true,
                    cells = {["fino-candidate"] = one, lune = one, luau = one}},
                {program = "bench/tests/c.lua", name = "run", compared = false,
                    cells = {["fino-candidate"] = one, luau = one}},
            },
        }
        local found = false
        for _, rows_of in tables_of(page.render(results)) do
            if rows_of[1][2] ~= nil and support.starts_with(rows_of[1][2].text, "Runtime that cannot run it") then
                found = true
                test.equal(#rows_of, 2)
                contains(rows_of[2][1].text, "bench/tests/c.lua")
                contains(rows_of[2][2].text, "Lune")
                contains(rows_of[2][3].text, `Lune has no getfenv {why}`)
            end
        end
        test.equal(found, true)
    end,

    ["the page says the same after a round trip through results.json"] = function(ctx)
        for _, busy in {false, true} do
            local results = make(ctx, busy)
            test.equal(page.render(json.decode(results_file.encode(results))), page.render(results))
        end
    end,

    ["text from a runtime is escaped"] = function(ctx)
        local results = make(ctx)
        results.unexpected_failures = {"<script>alert('x')</script>"}
        lacks(page.render(results), "<script>alert(")
    end,
}
