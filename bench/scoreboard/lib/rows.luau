--!strict
-- One line of the scoreboard: the samples of a metric per runtime, the cells
-- they become, and the ranking of those cells.
local json = require("./ordered-json")
local load = require("./load")
local manifest = require("./manifest")
local types = require("./types")

-- A row while it is measured. `order` lists the cells in the order they were
-- decided, which is the order problems are reported in.
export type Collector = {
    id: string,
    group: string,
    title: string,
    unit: string,
    better: string,
    detail: string,
    samples: {[string]: {number}},
    sampled: {string},
    cells: {[string]: types.Cell},
    order: {string},
    medians: {[string]: {[string]: {number}}}, -- further values, summarized by their median
    totals: {[string]: {[string]: number}}, -- further values, summed over the samples
    notes: {[string]: string}, -- a caveat shown in the runtime's cell
    judge: ((types.Cell) -> ())?, -- applied to each cell that has a result
    load: {[string]: load.Seen},
}

local function new(id: string, group: string, title: string, unit: string, better: string, detail: string?): Collector
    return {
        id = id, group = group, title = title, unit = unit, better = better, detail = detail or "",
        samples = {}, sampled = {}, cells = {}, order = {}, medians = {}, totals = {}, notes = {}, load = {},
    }
end

-- Record one sample, with further values to summarize beside it.
local function add(row: Collector, runtime: string, value: number, totals: {[string]: number}?, medians: {[string]: number}?)
    local samples = row.samples[runtime]
    if samples == nil then
        samples = {}
        row.samples[runtime] = samples
        table.insert(row.sampled, runtime)
        row.medians[runtime] = {}
        row.totals[runtime] = {}
    end
    table.insert(samples, value)
    for name, number in medians or {} do
        local values = row.medians[runtime][name] or {}
        row.medians[runtime][name] = values
        table.insert(values, number)
    end
    for name, number in totals or {} do
        row.totals[runtime][name] = (row.totals[runtime][name] or 0) + number
    end
end

local function decide(row: Collector, runtime: string, cell: types.Cell)
    if row.cells[runtime] == nil then
        table.insert(row.order, runtime)
    end
    row.cells[runtime] = cell
end

-- Give the runtime no result on this row. Samples it already has are dropped:
-- a cell is the median of a complete set of runs or nothing.
local function mark(row: Collector, runtime: string, status: string, reason: string)
    decide(row, runtime, {status = status, reason = reason})
    if row.samples[runtime] ~= nil then
        row.samples[runtime] = nil
        table.remove(row.sampled, table.find(row.sampled, runtime))
    end
end

local function stopped(row: Collector, runtime: string): boolean
    return row.cells[runtime] ~= nil
end

local function median(values: {number}): number
    local ordered = table.clone(values)
    table.sort(ordered)
    local middle = #ordered // 2
    if #ordered % 2 == 1 then
        return ordered[middle + 1]
    end
    return (ordered[middle] + ordered[middle + 1]) / 2
end

local function quantile(ordered: {number}, share: number): number
    local position = (#ordered - 1) * share
    local low = math.floor(position)
    local high = math.min(low + 1, #ordered - 1)
    return ordered[low + 1] + (ordered[high + 1] - ordered[low + 1]) * (position - low)
end

-- Median and spread. The spread is the interquartile range, or the full range
-- when there are fewer than four samples.
local function summarize(samples: {number}): types.Spread
    local ordered = table.clone(samples)
    table.sort(ordered)
    local quartiles = #ordered >= 4
    return {
        n = #ordered,
        median = median(ordered),
        min = ordered[1],
        max = ordered[#ordered],
        low = if quartiles then quantile(ordered, 0.25) else ordered[1],
        high = if quartiles then quantile(ordered, 0.75) else ordered[#ordered],
    }
end

local function can_lead(role: types.Role?): boolean
    return role == "fino" or role == "contender"
end

-- Compute the leader, each cell's distance from it and the noise flags.
--
-- Only `ok` cells are ranked. A cell that failed or timed out has no median,
-- and an `unranked` cell has one that is not comparable; neither is ever the
-- leader or gets a distance, and nothing about them changes how the other
-- cells are ranked against each other.
--
-- The leader is the best median among Fino and the contenders; reference
-- columns are compared with it but cannot lead. `leaders` has every Fino or
-- contender column whose median equals the best one, so a tie shows more than
-- one first place; `leader` is the first of them in column order. `vs_first` is
-- how many times worse than the leader a cell is: 1 for the leader, below 1 for
-- a reference column that beats it. Two cells are within noise of each other
-- when their spreads overlap; that is unknown for a single sample.
local function rank(row: types.Row, runtimes: {types.Runtime})
    local lower = row.better == "lower"
    local roles: {[string]: types.Role} = {}
    local known: {string} = {}
    for _, runtime in runtimes do
        roles[runtime.id] = runtime.role
        table.insert(known, runtime.id)
    end
    local others: {string} = {}
    for id in row.cells do
        if roles[id] == nil then
            table.insert(others, id)
        end
    end
    table.sort(others)
    table.move(others, 1, #others, #known + 1, known)

    type Entry = {id: string, cell: types.Cell, median: number, n: number, low: number, high: number, leads: boolean}
    local entries: {Entry} = {}
    local first: Entry? = nil
    local overall: Entry? = nil
    for _, id in known do
        local cell = row.cells[id]
        if cell ~= nil and cell.status == "ok" then
            local value = assert(cell.median, "a ranked cell needs a median")
            local entry: Entry = {
                id = id, cell = cell, median = value, n = cell.n or 0,
                low = cell.low or value, high = cell.high or value, leads = can_lead(roles[id]),
            }
            local function beats(other: Entry?): boolean
                return other == nil or (if lower then value < other.median else value > other.median)
            end
            table.insert(entries, entry)
            overall = if beats(overall) then entry else overall
            first = if entry.leads and beats(first) then entry else first
        end
    end

    local leaders: {string} = {}
    row.leader = if first then first.id else nil
    row.leaders = leaders
    row.leader_overall = if overall then overall.id else nil
    row.within_noise = nil
    if first == nil then
        return
    end
    local contested = false
    for _, entry in entries do
        local cell = entry.cell
        if first.median > 0 and entry.median > 0 then
            local ratio = if lower then entry.median / first.median else first.median / entry.median
            cell.vs_first = ratio
            cell.within_5pct = ratio <= 1.05
        end
        if entry.leads and entry.median == first.median then
            table.insert(leaders, entry.id)
        elseif entry.n >= 2 and first.n >= 2 then
            local overlap = entry.low <= first.high and first.low <= entry.high
            cell.within_noise_of_first = overlap
            contested = contested or (overlap and entry.leads)
        end
    end
    if first.n >= 2 then
        row.within_noise = contested
    end
end

-- Turn the samples into cells, judge every cell against the manifest and rank them.
local function finish(row: Collector, runtimes: {types.Runtime}, expectations: {types.Expectation}, cores: number): types.Row
    for _, id in row.sampled do
        local spread = summarize(row.samples[id])
        local cell: types.Cell = {
            status = "ok", n = spread.n, median = spread.median, min = spread.min, max = spread.max, low = spread.low,
            high = spread.high, samples = row.samples[id],
        }
        local fields = cell :: {[string]: any}
        for name, values in row.medians[id] do
            fields[name] = median(values)
        end
        for name, total in row.totals[id] do
            fields[name] = total
        end
        if row.judge ~= nil then
            row.judge(cell)
        end
        decide(row, id, cell)
    end
    for _, runtime in runtimes do
        if row.cells[runtime.id] == nil then
            decide(row, runtime.id, {status = "unsupported", reason = "not measured"})
        end
        local cell = row.cells[runtime.id]
        if cell.status ~= "unsupported" then
            cell.note = row.notes[runtime.id]
        end
        local seen = row.load[runtime.id]
        if seen ~= nil and cell.median ~= nil then
            cell.load = load.summary(seen, cores)
        end
        manifest.judge(cell, manifest.expectation_for(expectations, row.id, runtime))
    end
    local result: types.Row = {
        id = row.id, group = row.group, title = row.title, unit = row.unit, better = row.better, detail = row.detail,
        cells = json.ordered(row.cells, row.order), leaders = {},
    }
    rank(result, runtimes)
    return result
end

return {
    new = new, add = add, decide = decide, mark = mark, stopped = stopped, finish = finish,
    median = median, summarize = summarize, rank = rank,
}
