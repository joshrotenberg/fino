--!strict
-- How results.json is put into words: numbers with units, column titles and
-- outcomes. The table and the page share it. Every ranking (leader, distance
-- from first, within 5%, within noise) is read from the results; nothing is
-- judged again here.
local text = require("./text")
local types = require("./types")

type Names = {[string]: string}

local ROLES: {types.Role} = {"fino", "contender", "reference"}

-- A number with `digits` significant figures and commas between thousands.
local function number(value: number, digits: number?): string
    local figures = digits or 3
    if value == 0 then
        return "0"
    end
    local magnitude = math.abs(value)
    if magnitude >= 10 ^ figures then
        return text.grouped(value)
    end
    local decimals = figures - 1
    while magnitude >= 10 and decimals > 0 do
        magnitude /= 10
        decimals -= 1
    end
    while magnitude < 1 and decimals < 9 do
        magnitude *= 10
        decimals += 1
    end
    return text.grouped(value, decimals)
end

-- A share as a percentage that never rounds a non-zero value to zero.
local function percent(share: number): string
    if share > 0 and share < 0.0001 then
        return "under 0.01%"
    end
    return string.format(if share < 0.1 then "%.2f%%" else "%.0f%%", share * 100)
end

-- The factor to multiply a value by, and the unit it then has.
local function scale(value: number, unit: string): (number, string)
    if unit == "s" and value < 1e-3 then
        return 1e6, "µs"
    elseif unit == "s" and value < 1 then
        return 1e3, "ms"
    elseif unit == "bytes" then
        return 1 / 1048576, "MiB"
    end
    return 1, unit
end

local function quantity(value: number, unit: string): string
    if unit == "req/s" then
        return `{text.grouped(value)} req/s`
    end
    local factor, label = scale(value, unit)
    return `{number(value * factor)} {label}`
end

-- `low–high unit`, both ends on the scale of the upper end.
local function interval(low: number, high: number, unit: string): string
    if unit == "req/s" then
        return `{text.grouped(low)}–{text.grouped(high)} {unit}`
    end
    local factor, label = scale(high, unit)
    return `{number(low * factor)}–{number(high * factor)} {label}`
end

-- `1 core`, `0.5 cores`.
local function cores(count: number): string
    return string.format("%g", count) .. (if count == 1 then " core" else " cores")
end

local function column_title(runtime: types.RuntimeInfo): string
    if runtime.role ~= "fino" then
        return runtime.name
    end
    return `Fino ({runtime.label}{if runtime.baseline then ", baseline" else ""})`
end

-- The columns that were measured: Fino first, reference columns last.
local function columns(results: types.Results): {types.RuntimeInfo}
    local ordered: {types.RuntimeInfo} = {}
    for _, role in ROLES do
        for _, runtime in results.runtimes do
            if runtime.role == role and runtime.status == "present" then
                table.insert(ordered, runtime)
            end
        end
    end
    return ordered
end

local function titles(runtimes: {types.RuntimeInfo}): Names
    local names: Names = {}
    for _, runtime in runtimes do
        names[runtime.id] = column_title(runtime)
    end
    return names
end

local function leads(row: types.Row, runtime: string): boolean
    return table.find(row.leaders, runtime) ~= nil
end

-- The badge of a first place.
local function first_word(row: types.Row): string
    return if #row.leaders > 1 then "1st (tie)" else "1st"
end

-- `failed (known)`, `timeout (unexpected)`, `not ranked`, ... for a cell that
-- is not ranked, or for a suite program a runtime did not complete.
local function outcome(cell: {status: string, expected: string?}): string
    if cell.status == "unranked" then
        return "not ranked"
    elseif cell.status ~= "failed" and cell.status ~= "timeout" then
        return cell.status
    end
    return `{cell.status} ({if cell.expected ~= nil then "known" else "unexpected"})`
end

-- `socket errors 0.26%`; the share is shown even when it is zero.
local function error_share(share: number): string
    return "socket errors " .. (if share == 0 then "0%" else percent(share))
end

-- A cell's place relative to the row's leader, or "" when it has none.
local function standing(row: types.Row, runtime: string): string
    local cell = row.cells[runtime]
    local ratio = cell.vs_first
    if row.leader == nil or ratio == nil then
        return ""
    elseif leads(row, runtime) then
        return first_word(row)
    end
    local size, throughput = row.unit == "bytes", row.better == "higher"
    if ratio < 1 then
        local ahead = if throughput then "higher" elseif size then "smaller" else "faster"
        return `{number(1 / ratio)}× {ahead} than 1st`
    elseif cell.within_5pct then
        return string.format("within 5%% (+%.1f%%)", (ratio - 1) * 100)
    end
    return `{number(ratio)}× {if size then "larger" elseif throughput then "lower" else "slower"}`
end

local function pad(value: string, width: number, right: boolean): string
    local space = (" "):rep(width - text.length(value))
    return if right then space .. value else value .. space
end

-- The scoreboard as plain text.
local function text_table(results: types.Results): string
    local runtimes = columns(results)
    local names = titles(runtimes)
    local header = {"row"}
    for _, runtime in runtimes do
        table.insert(header, names[runtime.id])
    end
    local lines = {header}
    for _, row in results.rows do
        local line = {row.title}
        for _, runtime in runtimes do
            local cell = row.cells[runtime.id]
            local shown = "-"
            if cell ~= nil and cell.status == "ok" then
                shown = quantity(assert(cell.median), row.unit) .. (if leads(row, runtime.id) then " *" else "")
            elseif cell ~= nil and cell.status == "unranked" then
                shown = `({quantity(assert(cell.median), row.unit)}, not ranked)`
            elseif cell ~= nil and cell.status ~= "unsupported" then
                shown = outcome(cell)
            end
            table.insert(line, shown)
        end
        table.insert(lines, line)
    end
    local widths: {number} = {}
    for index in header do
        local width = 0
        for _, line in lines do
            width = math.max(width, text.length(line[index]))
        end
        widths[index] = width
    end
    local out: {string} = {}
    for _, line in lines do
        local padded: {string} = {}
        for index, value in line do
            table.insert(padded, pad(value, widths[index], index > 1))
        end
        table.insert(out, (table.concat(padded, "  "):gsub("%s+$", "")))
    end
    table.insert(out, "* = first among Fino and the contenders; a failed, timed-out or unranked cell is never first")
    return table.concat(out, "\n")
end

return {
    number = number, percent = percent, quantity = quantity, interval = interval, cores = cores,
    column_title = column_title, columns = columns, titles = titles, leads = leads, first_word = first_word,
    outcome = outcome, error_share = error_share, standing = standing, text_table = text_table,
}
