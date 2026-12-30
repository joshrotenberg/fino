--!strict
-- Ranking, and how samples become cells.
local http = require("../lib/groups/http")
local manifest = require("../lib/manifest")
local rows = require("../lib/rows")
local support = require("./support")
local test = require("@fino/test")
local types = require("../lib/types")

local ok, near = support.ok, support.near
local MAIN, LUNE = support.column("fino-main", "fino"), support.column("lune")
local COLUMNS = {MAIN, LUNE, support.column("zune"), support.column("luau", "reference")}

local function ranked(better: string, cells: {[string]: types.Cell}): types.Row
    local row: types.Row = {
        id = "row", group = "g", title = "", unit = "s", better = better, detail = "", cells = cells, leaders = {},
    }
    rows.rank(row, COLUMNS)
    return row
end

-- An HTTP row from the runs of each column: rate, responses, socket errors.
local function http_row(runs: {[string]: {{number}}}): types.Row
    local row = rows.new("http-plaintext-1024", "http", "Plaintext", "req/s", "higher")
    row.judge = http.judge_socket_errors
    for _, column in COLUMNS do
        for _, run in runs[column.id] or {} do
            rows.add(row, column.id, run[1], {responses = run[2], socket_errors = run[3]})
        end
    end
    return rows.finish(row, COLUMNS, {}, 4)
end

return {
    ["lower is better"] = function()
        local row = ranked("lower", {["fino-main"] = ok(2), lune = ok(1), zune = ok(1.04)})
        test.equal(row.leader, "lune")
        test.equal(row.leaders, {"lune"})
        test.equal(row.cells.lune.vs_first, 1)
        test.equal(row.cells["fino-main"].vs_first, 2)
        test.equal(row.cells["fino-main"].within_5pct, false)
        test.equal(row.cells.zune.within_5pct, true)
    end,

    ["within 5% is at most 1.05 times worse"] = function()
        local runtimes = {support.column("lune"), support.column("zune"), support.column("seal"), support.column("lute")}
        local row: any = {id = "r", better = "lower", cells = {
            lune = support.ok(1), zune = support.ok(1.05), seal = support.ok(1.0501), lute = support.ok(1.02),
        }}
        rows.rank(row, runtimes)
        test.equal(row.cells.zune.within_5pct, true)
        test.equal(row.cells.lute.within_5pct, true)
        test.equal(row.cells.seal.within_5pct, false)
    end,

    ["higher is better"] = function()
        local row = ranked("higher", {["fino-main"] = ok(1000), lune = ok(4000), zune = ok(3900)})
        test.equal(row.leader, "lune")
        test.equal(row.cells["fino-main"].vs_first, 4)
        test.equal(row.cells.zune.within_5pct, true)
        test.equal(row.cells["fino-main"].within_5pct, false)
    end,

    ["a reference is compared but cannot lead"] = function()
        local row = ranked("lower", {["fino-main"] = ok(2), lune = ok(4), luau = ok(1)})
        test.equal(row.leader, "fino-main")
        test.equal(row.leader_overall, "luau")
        test.equal(row.cells.luau.vs_first, 0.5)
    end,

    ["a tie gives every tied column first place"] = function()
        local row = ranked("lower", {["fino-main"] = ok(1), lune = ok(1), zune = ok(3)})
        test.equal(row.leaders, {"fino-main", "lune"})
        test.equal(row.leader, "fino-main")
        test.equal(row.cells.lune.vs_first, 1)
        test.equal(row.cells.lune.within_noise_of_first, nil)
        test.equal(row.cells.zune.vs_first, 3)
    end,

    ["a timeout is not ranked"] = function()
        local row = ranked("lower",
            {["fino-main"] = {status = "timeout", reason = "no result within 120 s"}, lune = ok(5), zune = ok(9)})
        test.equal(row.leaders, {"lune"})
        test.equal(row.cells["fino-main"], {status = "timeout", reason = "no result within 120 s"})
    end,

    ["a failure is not ranked"] = function()
        local row = ranked("higher", {["fino-main"] = {status = "failed", reason = "exit 1"}, lune = ok(5), zune = ok(9)})
        test.equal(row.leaders, {"zune"})
        test.equal(row.cells["fino-main"].vs_first, nil)
    end,

    -- Whatever a column measured, replacing its result with a failure or a
    -- timeout leaves it without a place and the other columns as they were.
    ["failing never improves a place"] = function()
        for _, better in {"lower", "higher"} do
            for _, median in {0.001, 1, 400} do
                for _, status in {"failed", "timeout"} do
                    local before = ranked(better, {["fino-main"] = ok(median), lune = ok(2), zune = ok(3)})
                    local after = ranked(better,
                        {["fino-main"] = {status = status, reason = "x"}, lune = ok(2), zune = ok(3)})
                    local others = ranked(better, {lune = ok(2), zune = ok(3)})
                    test.equal(table.find(after.leaders, "fino-main"), nil)
                    test.equal(after.cells["fino-main"].vs_first, nil)
                    test.equal(after.cells.lune, others.cells.lune)
                    test.equal(after.cells.zune, others.cells.zune)
                    if not table.find(before.leaders, "fino-main") then
                        test.equal(after.leaders, before.leaders)
                    end
                end
            end
        end
    end,

    ["a missing cell"] = function()
        local row = ranked("lower", {lune = ok(2)})
        test.equal(row.leaders, {"lune"})
        test.equal(row.cells["fino-main"], nil)
        test.equal(row.cells.luau, nil)
    end,

    ["no result at all"] = function()
        local row = ranked("lower", {
            ["fino-main"] = {status = "failed", reason = "x"}, lune = {status = "unsupported", reason = "no program"},
            luau = ok(1),
        })
        test.equal(row.leader, nil)
        test.equal(#row.leaders, 0)
        test.equal(row.leader_overall, "luau")
        test.equal(row.within_noise, nil)
    end,

    ["within noise"] = function()
        local row = ranked("lower", {["fino-main"] = ok(1.1, 0.9, 1.3), lune = ok(1, 0.8, 1.2), zune = ok(5, 4, 6)})
        test.equal(row.within_noise, true)
        test.equal(row.cells["fino-main"].within_noise_of_first, true)
        test.equal(row.cells.zune.within_noise_of_first, false)
        test.equal(ranked("lower", {["fino-main"] = ok(2, 1.9, 2.1), lune = ok(1, 0.9, 1.1)}).within_noise, false)
        test.equal(ranked("lower", {["fino-main"] = ok(2, nil, nil, 1), lune = ok(1, nil, nil, 1)}).within_noise, nil)
    end,

    ["a failure discards the samples before it"] = function()
        local row = rows.new("tasks-16000", "tasks", "Tasks", "s", "lower")
        rows.add(row, "fino-main", 0.001) -- a fast first run, then a timeout
        rows.mark(row, "fino-main", "timeout", "no result within 120 s")
        rows.add(row, "lune", 2)
        local result = rows.finish(row, COLUMNS, {}, 4)
        test.equal(result.cells["fino-main"].status, "timeout")
        test.equal(result.cells["fino-main"].median, nil)
        test.equal(result.leaders, {"lune"})
        test.equal(manifest.is_unexpected(result.cells["fino-main"] :: any), true)
        test.equal(result.cells.zune.status, "unsupported")
    end,

    ["totals are summed, medians are medians, and the limit itself is not above the limit"] = function()
        local row = rows.new("http-plaintext-8", "http", "Plaintext", "req/s", "higher")
        row.judge = http.judge_socket_errors
        rows.add(row, "lune", 1000, {socket_errors = 1, responses = 99}, {p50_seconds = 0.1})
        rows.add(row, "lune", 3000, {socket_errors = 3, responses = 297}, {p50_seconds = 0.3})
        local cell = rows.finish(row, COLUMNS, {}, 4).cells.lune
        test.equal(cell.socket_errors, 4)
        test.equal(cell.responses, 396)
        near(cell.socket_error_rate, 0.01)
        test.equal(cell.status, "ok")
        near(cell.p50_seconds, 0.2)
        local empty: types.Cell = {status = "ok", socket_errors = 0, responses = 0}
        http.judge_socket_errors(empty)
        test.equal(empty.socket_error_rate, 0)
    end,

    -- An HTTP cell is judged once, on the socket errors of all its runs
    -- together. These are three observed runs: 1.04%, 0.005% and 0.26%.
    ["one bad run does not decide"] = function()
        local bad, clean, middle = {27_000, 53_858, 565}, {32_000, 64_000, 3}, {31_000, 62_000, 162}
        for _, order in {{bad, clean, middle}, {middle, clean, bad}, {clean, bad, middle}} do
            local cell = http_row({lune = order, zune = {{10, 100, 0}}}).cells.lune
            test.equal(cell.status, "ok")
            test.equal(cell.median, 31_000)
            near(cell.socket_error_rate, 730 / (179_858 + 730))
        end
    end,

    ["a clean cell still shows its rate"] = function()
        local cell = http_row({lune = {{1000, 5000, 0}}}).cells.lune
        test.equal(cell.status, "ok")
        test.equal(cell.socket_error_rate, 0)
        test.equal(cell.socket_errors, 0)
    end,

    ["a cell over the limit keeps its number but not its rank"] = function()
        local row = http_row({lune = {{50_000, 9_800, 200}, {52_000, 9_800, 200}}, zune = {{10, 100, 0}}})
        local cell = row.cells.lune
        test.equal(cell.status, "unranked")
        test.equal(cell.median, 51_000)
        near(cell.socket_error_rate, 0.02)
        test.equal(cell.reason, "400 socket errors against 19,600 responses over 2 runs: 2.00% of the requests,"
            .. " above the 1% limit")
        test.equal(row.leaders, {"zune"}) -- 10 req/s leads: the unranked 51,000 is not compared
        test.equal(cell.vs_first, nil)
        test.equal(row.cells.zune.vs_first, 1)
    end,

    ["an unranked rival is no problem but an unranked Fino is"] = function()
        local row = http_row({lune = {{50_000, 9_800, 200}}, ["fino-main"] = {{900, 9_800, 200}}})
        test.equal(manifest.is_unexpected(row.cells.lune :: any), false)
        test.equal(manifest.cell_problem(row.cells.lune :: any, LUNE.role), nil)
        support.contains(manifest.cell_problem(row.cells["fino-main"] :: any, MAIN.role), "not ranked")
        test.equal(#row.leaders, 0)
    end,

    ["a cell carries its load and a failed cell has none"] = function()
        local row = rows.new("a", "tasks", "A", "s", "lower")
        rows.add(row, "lune", 1)
        rows.mark(row, "zune", "failed", "exit 1")
        row.load.lune = {load_average_max = 8.4, elapsed = 4, busy = 12, own = 3}
        row.load.zune = table.clone(row.load.lune)
        local cells = rows.finish(row, COLUMNS, {}, 4).cells
        local seen = assert(cells.lune.load)
        test.equal(seen.load_average_max, 8.4)
        near(seen.others_cores, 2.25)
        test.equal(cells.zune.load, nil)
    end,

    ["the spread is the interquartile range from four samples on"] = function()
        test.equal(rows.summarize({4, 1, 3, 2}), {n = 4, median = 2.5, min = 1, max = 4, low = 1.75, high = 3.25})
        test.equal(rows.summarize({3, 1, 2}), {n = 3, median = 2, min = 1, max = 3, low = 1, high = 3})
    end,
}
