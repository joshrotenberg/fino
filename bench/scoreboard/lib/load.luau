--!strict
-- How busy the machine was while a cell was measured.
local system = require("./system")
local types = require("./types")

-- A cell is marked as measured on a busy machine when, while it was measured,
-- other processes used more than this share of the machine's cores, and the
-- page says so at the top. It also says so when the 1-minute load average went
-- above the number of cores, which the benchmarks alone never cause.
local BUSY_SHARE = 0.25

-- What `watch` added up for one cell. `busy` and `own` are absent where the
-- CPU time of the machine cannot be read.
export type Seen = {load_average_max: number, elapsed: number, busy: number?, own: number?}

-- Where the numbers come from; a test gives its own.
export type Readings = {
    load_average: () -> number,
    busy: () -> number?, -- CPU seconds the machine has spent not idle
    own: () -> number, -- CPU seconds of the child processes waited for
    clock: () -> number,
}

export type Watcher = {readings: Readings, load_average_max: number, samples: number}

local function readings(ctx: system.Context): Readings
    return {
        load_average = function()
            return system.load_averages(ctx)[1]
        end,
        busy = function()
            return system.machine_cpu_seconds(ctx)
        end,
        own = function()
            return system.children_cpu_seconds(ctx)
        end,
        clock = os.clock,
    }
end

local function new(source: Readings): Watcher
    return {readings = source, load_average_max = source.load_average(), samples = 1}
end

local function sample(watcher: Watcher): number
    local value = watcher.readings.load_average()
    watcher.load_average_max = math.max(watcher.load_average_max, value)
    watcher.samples += 1
    return value
end

-- Run one measurement, a function that starts the processes it measures and
-- waits for all of them. The load average is sampled before and after. The CPU
-- time of the whole machine meanwhile, less that of the measured processes, is
-- what other processes used; it is added up per cell, in the runtime's entry
-- of each of `cells`.
local function watch<T...>(watcher: Watcher, cells: {{[string]: Seen}}, runtime: string, measure: () -> T...): T...
    local source = watcher.readings
    local before = sample(watcher)
    local busy, own, began = source.busy(), source.own(), source.clock()
    local function record(...: T...): T...
        local elapsed = source.clock() - began
        local highest = math.max(before, sample(watcher))
        local used_busy = if busy ~= nil then (source.busy() or busy) - busy else nil
        local used_own = if busy ~= nil then source.own() - own else nil
        for _, cell in cells do
            local seen: Seen = cell[runtime] or {load_average_max = 0, elapsed = 0}
            cell[runtime] = seen
            seen.load_average_max = math.max(seen.load_average_max, highest)
            seen.elapsed += elapsed
            if used_busy ~= nil and used_own ~= nil then
                seen.busy = (seen.busy or 0) + used_busy
                seen.own = (seen.own or 0) + used_own
            end
        end
        return ...
    end
    return record(measure())
end

-- The cell's `load` entry: the highest load average sampled around its
-- measurements, and the cores other processes used during them on average
-- (absent when unknown, or when the cell was measured for too short a time).
local function summary(seen: Seen, cores: number): types.CellLoad
    local others: number? = nil
    if seen.busy ~= nil and seen.own ~= nil and seen.elapsed >= 0.2 then
        others = math.max(0, seen.busy - seen.own) / seen.elapsed
    end
    return {
        load_average_max = seen.load_average_max,
        others_cores = others,
        busy = others ~= nil and others > BUSY_SHARE * cores,
    }
end

return {BUSY_SHARE = BUSY_SHARE, readings = readings, new = new, sample = sample, watch = watch, summary = summary}
