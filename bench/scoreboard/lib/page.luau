--!strict
-- index.html: results.json as one self-contained page, with inline CSS and a
-- few lines of inline script for the theme switch. It loads nothing from the
-- network, and it shows the rankings results.json holds.
local assets = require("./page-assets")
local json = require("./ordered-json")
local text = require("./text")
local types = require("./types")
local words = require("./words")

local escape = text.escape_html

-- What every section of the page is made from.
type View = {
    results: types.Results,
    runtimes: {types.RuntimeInfo}, -- the columns, in the order shown
    names: {[string]: string}, -- column titles by runtime id
    first_reference: string?, -- the column the reference columns start at
}

type Heading = {title: string, number: boolean?}

local function cut(value: string?, limit: number): string
    return escape(text.first_characters(value or "", limit))
end

local function code(value: string): string
    return `<code>{escape(value)}</code>`
end

local function small(html: string): string
    return `<br><small>{html}</small>`
end

local function td(html: string | number): string
    return `<td>{html}</td>`
end

local function td_number(html: string | number): string
    return `<td class="num">{html}</td>`
end

local function tr(...: string): string
    return `<tr>{table.concat({...})}</tr>`
end

local function headings(titles: {string}): {Heading}
    local result: {Heading} = {}
    for _, title in titles do
        table.insert(result, {title = title})
    end
    return result
end

-- A table without the first-column styling of the scoreboard.
local function plain_table(columns: {Heading}, rows: {string}): string
    local head: {string} = {}
    for _, column in columns do
        table.insert(head, `<th scope="col"{if column.number then ' class="num"' else ""}>{escape(column.title)}</th>`)
    end
    return `<div class="scroll"><table class="plain"><thead><tr>{table.concat(head)}</tr></thead>`
        .. `<tbody>{table.concat(rows)}</tbody></table></div>`
end

local function class_attribute(classes: {string}): string
    return if #classes > 0 then ` class="{table.concat(classes, " ")}"` else ""
end

local function spans(class: string, lines: {string}): string
    local result: {string} = {}
    for _, line in lines do
        table.insert(result, `<span class="{class}">{escape(line)}</span>`)
    end
    return table.concat(result)
end

local function value_span(value: string): string
    return `<span class="value">{escape(value)}</span>`
end

-- --------------------------------------------------------------------------
-- The scoreboard

-- The caveats of a cell that has a number.
local function alerts_of(cell: types.Cell): {string}
    local alerts: {string} = {}
    if cell.note ~= nil then
        table.insert(alerts, cell.note)
    end
    if cell.load ~= nil and cell.load.busy then
        table.insert(alerts, string.format("busy machine: others used %.1f cores", cell.load.others_cores or 0))
    end
    if cell.stale_expectation ~= nil then
        table.insert(alerts, "listed as a known failure, but it did not happen")
    end
    return alerts
end

local function spread_of(cell: types.Cell, unit: string): string
    if (cell.n or 0) < 2 then
        return "single sample: no spread"
    end
    local kind = if (cell.n or 0) >= 4 then "interquartile range" else "range"
    return `{kind} {words.interval(assert(cell.low), assert(cell.high), unit)}, {cell.n} samples`
end

-- The classes, contents and tooltip of a cell, by its status.
local function ranked_cell(row: types.Row, id: string, cell: types.Cell): ({string}, string, string)
    local first = words.leads(row, id)
    local place = if first then `<span>{words.first_word(row)}</span>` else escape(words.standing(row, id))
    local more: {string} = {}
    if cell.p50_seconds ~= nil and cell.p99_seconds ~= nil then
        table.insert(more, `p50 {words.quantity(cell.p50_seconds, "s")}`)
        table.insert(more, `p99 {words.quantity(cell.p99_seconds, "s")}`)
    end
    if cell.programs_compared ~= nil then
        table.insert(more, `all {cell.programs_compared} compared programs`)
    end
    if (cell.n or 0) >= 2 then
        table.insert(more, words.interval(assert(cell.low), assert(cell.high), row.unit))
    end
    if cell.within_noise_of_first then
        table.insert(more, "within noise of 1st")
    end
    local alerts = alerts_of(cell)
    if cell.socket_error_rate ~= nil then
        table.insert(if (cell.socket_errors or 0) > 0 then alerts else more, words.error_share(cell.socket_error_rate))
    end
    local share = if cell.vs_first then math.clamp(100 / cell.vs_first, 2, 100) else 100
    local median = words.quantity(assert(cell.median), row.unit)
    local bar = string.format('<span class="bar" aria-hidden="true"><i style="width:%.1f%%"></i></span>', share)
    local body = `{value_span(median)}{bar}<span class="place">{place}</span>`
        .. spans("more", more) .. spans("more alert", alerts)
    return if first then {"first"} else {}, body, `median {median}; {spread_of(cell, row.unit)}`
end

-- A number that is shown but not compared: no place, no bar, never first.
local function unranked_cell(row: types.Row, cell: types.Cell, limit: number): ({string}, string, string)
    local why = cell.reason or ""
    if cell.socket_error_rate ~= nil then
        why = `{words.error_share(cell.socket_error_rate)}, above the {text.whole_percent(limit)} limit`
    end
    local notes = alerts_of(cell)
    table.insert(notes, 1, `not ranked: {why}`)
    local median = words.quantity(assert(cell.median), row.unit)
    local body = `{value_span(median)}<span class="bar" aria-hidden="true"></span>{spans("more alert", notes)}`
    return {"unranked"}, body, `median {median}, not ranked: {cell.reason or ""}`
end

local function empty_cell(cell: types.Cell): ({string}, string, string)
    local reason = cell.reason or ""
    if cell.status == "unsupported" then
        return {"quiet"}, value_span("n/a"), reason
    end
    local known = cell.expected ~= nil
    local class, note, mark = "quiet", reason, ""
    if cell.status ~= "skipped" then
        class = if known then "known" else "problem"
        note = `not ranked; {if known then "known" else "unexpected"}, see below`
        mark = "✕ "
    end
    if (cell.programs_missed or 0) > 0 then
        note = `{cell.programs_missed} of {cell.programs_compared} programs not completed; {note}`
    end
    return {class}, value_span(mark .. cell.status) .. spans("more", {note}), reason
end

local function cell_html(view: View, row: types.Row, runtime: types.RuntimeInfo): string
    local cell: types.Cell = row.cells[runtime.id] or {status = "unsupported", reason = "not measured"}
    local own: {string}, body: string, title: string
    if cell.status == "ok" then
        own, body, title = ranked_cell(row, runtime.id, cell)
    elseif cell.status == "unranked" then
        own, body, title = unranked_cell(row, cell, view.results.http_error_limit)
    else
        own, body, title = empty_cell(cell)
    end
    local classes: {string} = {}
    if runtime.role == "fino" then
        table.insert(classes, "fino")
    end
    if runtime.id == view.first_reference then
        table.insert(classes, "ref-first")
    end
    table.move(own, 1, #own, #classes + 1, classes)
    return `<td{class_attribute(classes)} title="{escape(`{view.names[runtime.id]}: {title}`)}">{body}</td>`
end

local function column_heading(view: View, runtime: types.RuntimeInfo): string
    local fino = runtime.role == "fino"
    local classes: {string} = {}
    if fino then
        table.insert(classes, "fino")
    end
    if runtime.id == view.first_reference then
        table.insert(classes, "ref-first")
    end
    local role = ""
    if runtime.baseline then
        role = "<small>not under test</small>"
    elseif runtime.role == "reference" then
        role = "<small>reference</small>"
    end
    local version = (if fino then runtime.reported_version else runtime.version) or ""
    return `<th scope="col"{class_attribute(classes)}><span>{escape(view.names[runtime.id])}</span>`
        .. `<small>{escape(version)}</small>{role}</th>`
end

local function row_html(view: View, row: types.Row): string
    local direction = if row.better == "lower" then "lower is better" else "higher is better"
    local noise = ""
    if row.within_noise then
        noise = `<br><span class="noise" title="The leader's spread overlaps another contender's">within noise</span>`
    end
    local cells: {string} = {}
    for _, runtime in view.runtimes do
        table.insert(cells, cell_html(view, row, runtime))
    end
    local detail = escape(row.detail) .. (if row.detail ~= "" then "; " else "") .. direction
    return `<tr><th scope="row">{escape(row.title)}{small(detail)}{noise}</th>{table.concat(cells)}</tr>`
end

local function main_table(view: View): string
    local head = {'<th scope="col">Row</th>'}
    for _, runtime in view.runtimes do
        table.insert(head, column_heading(view, runtime))
    end
    local body: {string} = {}
    for _, group in view.results.groups do
        local rows: {string} = {}
        for _, row in view.results.rows do
            if row.group == group.id then
                table.insert(rows, row_html(view, row))
            end
        end
        if #rows > 0 then
            table.insert(body, `<tr class="group"><th colspan="{#view.runtimes + 1}" scope="colgroup">`
                .. `<div>{escape(group.title)}<span>{escape(group.about)}</span></div></th></tr>`)
            table.move(rows, 1, #rows, #body + 1, body)
        end
    end
    return `<div class="scroll"><table><thead><tr>{table.concat(head)}</tr></thead>`
        .. `<tbody>{table.concat(body)}</tbody></table></div>`
end

-- --------------------------------------------------------------------------
-- What the rows add up to

local function tile(label: string, value: string | number, about: string): string
    return `<div class="tile"><small>{label}</small><b>{value}</b><small>{about}</small></div>`
end

local function tiles(view: View): string
    local out: {string} = {}
    for _, runtime in view.runtimes do
        if runtime.role ~= "fino" then
            continue
        end
        local measured, first, near, noise, without = 0, 0, 0, 0, 0
        local worst, worst_title = 0, ""
        for _, row in view.results.rows do
            local cell = row.cells[runtime.id]
            if cell ~= nil and cell.status == "ok" and cell.vs_first ~= nil then
                measured += 1
                if words.leads(row, runtime.id) then
                    first += 1
                elseif cell.within_5pct then
                    near += 1
                elseif cell.within_noise_of_first then
                    noise += 1
                end
                if cell.vs_first > worst then
                    worst, worst_title = cell.vs_first, row.title
                end
            elseif cell ~= nil and (cell.status == "failed" or cell.status == "timeout" or cell.status == "unranked") then
                without += 1
            end
        end
        local label = escape(view.names[runtime.id])
        table.insert(out, tile(`{label}: first place`, `{first} of {measured}`, "rows with a result"))
        table.insert(out, tile(`{label}: not first, but close`, near + noise,
            `{near} within 5% of first, {noise} more within noise`))
        if measured > 0 then
            table.insert(out, tile(`{label}: furthest from first`, `{words.number(worst)}×`, escape(worst_title)))
        end
        table.insert(out, tile(`{label}: no result`, without, "rows that failed, timed out or are not ranked"))
    end
    return if #out > 0 then `<div class="tiles">{table.concat(out)}</div>` else ""
end

local function distance_text(row: types.Row, id: string): string
    local cell = row.cells[id]
    if cell == nil or cell.status == "unsupported" then
        return "n/a"
    elseif cell.status == "ok" then
        local place = words.standing(row, id)
        local shown = if place ~= "" then place else words.quantity(assert(cell.median), row.unit)
        return shown .. (if cell.within_noise_of_first then " (within noise)" else "")
    elseif cell.status == "unranked" then
        return `{words.quantity(assert(cell.median), row.unit)}, not ranked`
    end
    return words.outcome(cell) .. (if cell.status == "skipped" then "" else ", not ranked")
end

local function distance_table(view: View): string
    local columns = headings({"Row", "First"})
    local finos: {string} = {}
    for _, runtime in view.runtimes do
        if runtime.role == "fino" then
            table.insert(finos, runtime.id)
            table.insert(columns, {title = view.names[runtime.id], number = true})
        end
    end
    if #finos == 0 then
        return ""
    end
    local lines: {string} = {}
    for _, row in view.results.rows do
        local first = "no result"
        if row.leader ~= nil then
            local holders: {string} = {}
            for _, id in row.leaders do
                table.insert(holders, view.names[id])
            end
            local best = assert(row.cells[row.leader].median)
            first = `{table.concat(holders, ", ")}, {words.quantity(best, row.unit)}`
        end
        local cells: {string} = {}
        for _, id in finos do
            table.insert(cells, td_number(escape(distance_text(row, id))))
        end
        table.insert(lines, tr(td(escape(row.title)), td(escape(first)), table.concat(cells)))
    end
    return `<h2>Fino's distance from first</h2>{plain_table(columns, lines)}`
end

-- --------------------------------------------------------------------------
-- Failures

-- Why a cell or a suite program failed, and what the manifest says about it.
local function failure_text(failure: {reason: string?, expected: string?, expected_differs: string?},
    limit: number, listed: string): string
    local reason = cut(failure.reason, limit)
    if failure.expected ~= nil then
        reason ..= small(`Known: {escape(failure.expected)}`)
    elseif failure.expected_differs ~= nil then
        reason ..= small(`Not the failure the manifest lists{listed}, which is: {escape(failure.expected_differs)}`)
    end
    return reason
end

local function failure_list(view: View): string
    local lines: {string} = {}
    for _, row in view.results.rows do
        for _, runtime in view.runtimes do
            local cell = row.cells[runtime.id]
            if cell ~= nil and (cell.status == "failed" or cell.status == "timeout" or cell.status == "unranked") then
                table.insert(lines, tr(td(escape(row.title)), td(escape(view.names[runtime.id])),
                    td(escape(words.outcome(cell))), td(failure_text(cell, 400, " for this cell"))))
            end
        end
    end
    if #lines == 0 then
        return ""
    end
    return '<h2>Failures, timeouts and unranked cells</h2><p class="muted">A cell without a result is a failure or'
        .. " a timeout, never a silent gap, and it is never ranked. A failure is known when <code>manifest.json</code>"
        .. " lists it for a pinned runtime, or for the Fino column named as the baseline, and what happened matches"
        .. " the listed outcome and message. A Fino build under test has no known failures. Any other failure or"
        .. " timeout makes the command exit non-zero, and so does a listed failure that did not happen.</p>"
        .. plain_table(headings({"Row", "Runtime", "Outcome", "What happened"}), lines)
end

-- --------------------------------------------------------------------------
-- The Luau benchmark suite

local function details(summary: string, html: string): string
    return `<details><summary>{summary}</summary>{html}</details>`
end

local function count_of<T>(entries: {[string]: T}, test: (string, T) -> boolean): number
    local count = 0
    for key, entry in entries do
        count += if test(key, entry) then 1 else 0
    end
    return count
end

local function sorted_keys(object: {[string]: any}): {string}
    local names: {string} = {}
    for name in object do
        table.insert(names, name)
    end
    table.sort(names)
    return names
end

local function suite_about(suite: types.Suite): string
    local out = {
        `<p>{suite.programs_found} programs from <code>bench/tests</code>, <code>bench/micro_tests</code> and`,
        ` <code>bench/gc</code> of luau-lang/luau at tag {escape(suite.tag)} were tried;`,
        ` {suite.programs_standalone} run standalone`,
        if suite.reference ~= nil then " under the stock <code>luau</code> CLI" else "",
        `. {suite.programs_compared} of them are compared: their {suite.benchmarks_in_mean} benchmarks enter the geometric`,
        " mean, and a runtime that fails or times out on any of them has no mean and is not ranked.",
    }
    if #suite.not_compared > 0 then
        table.insert(out, ` {#suite.not_compared} more are run and reported but left out of the mean for every runtime,`
            .. " because a pinned runtime cannot run them; they are listed below.")
    end
    table.insert(out, ` {suite.held_back_files} upstream bench files are held back; they were never written to disk or`
        .. " read.</p>")
    return table.concat(out)
end

local function removed_table(view: View, suite: types.Suite): string
    local rows: {string} = {}
    for _, entry in suite.not_compared do
        for _, cause in entry.causes do
            table.insert(rows, tr(td(code(entry.program)), td(escape(view.names[cause.runtime] or cause.runtime)),
                td(escape(cause.known) .. small(cut(cause.reason, 240)))))
        end
    end
    return '<p class="muted">Left out of the mean. Only a failure of a pinned runtime that'
        .. " <code>manifest.json</code> lists, and that happened in this run with the listed message, takes a"
        .. " program out. A timeout never does, and neither does anything a Fino build does.</p>"
        .. plain_table(headings({"Program", "Runtime that cannot run it", "Why"}), rows)
end

local function luau_bench(view: View): string
    local suite = view.results.luau_bench
    if suite == nil then
        return ""
    end
    local names = view.names
    local ids: {string} = {}
    for _, id in suite.runtimes do
        if names[id] ~= nil then
            table.insert(ids, id)
        end
    end
    local left_out: {[string]: boolean} = {}
    for _, entry in suite.not_compared do
        left_out[entry.program] = true
    end
    local out = {"<h2>Luau benchmark suite</h2>", suite_about(suite)}
    if #suite.not_compared > 0 then
        table.insert(out, removed_table(view, suite))
    end

    local totals: {string} = {}
    local failures: {string} = {}
    for _, id in ids do
        local failed = suite.failed[id] or {}
        local programs = sorted_keys(failed)
        local known = count_of(failed, function(_, failure) return failure.expected ~= nil end)
        local timeouts = count_of(failed, function(_, failure) return failure.status == "timeout" end)
        local missed = count_of(failed, function(program) return not left_out[program] end)
        table.insert(totals, tr(td(escape(names[id])), td_number(suite.programs_standalone - #programs),
            td_number(#programs), td_number(missed), td_number(timeouts), td_number(known)))
        for _, program in programs do
            local where = if left_out[program] then " <small>not in the mean</small>" else ""
            table.insert(failures, tr(td(escape(names[id])), td(code(program) .. where),
                td(escape(words.outcome(failed[program]))), td(failure_text(failed[program], 240, ""))))
        end
    end
    table.insert(out, plain_table({
        {title = "Runtime"}, {title = "Programs completed", number = true}, {title = "Not completed", number = true},
        {title = "of which compared", number = true}, {title = "of which timeouts", number = true},
        {title = "of which known", number = true},
    }, totals))

    local columns = headings({"Program", "Benchmark"})
    for _, id in ids do
        table.insert(columns, {title = names[id], number = true})
    end
    local lines: {string} = {}
    for _, entry in suite.results do
        local best = math.huge
        for _, cell in entry.cells do
            best = math.min(best, cell.median)
        end
        local cells: {string} = {}
        for _, id in ids do
            local cell = entry.cells[id]
            if cell ~= nil then
                local shown = words.quantity(cell.median, "s")
                table.insert(cells, td_number(if cell.median == best then `<b>{shown}</b>` else shown))
            else
                local failure = (suite.failed[id] or {})[entry.program]
                local reason = if failure then failure.reason else ""
                local status = if failure then failure.status else "n/a"
                table.insert(cells, `<td class="num" title="{escape(reason)}">{escape(status)}</td>`)
            end
        end
        local aside = if entry.compared then "" else " <small>not in the mean</small>"
        table.insert(lines, tr(td(code(entry.program) .. aside), td(escape(entry.name)), table.concat(cells)))
    end
    table.insert(out, details(`All {#suite.results} benchmarks (median time; fastest in bold)`, plain_table(columns, lines)))
    if #failures > 0 then
        table.insert(out, details(`{#failures} programs a runtime did not complete`,
            plain_table(headings({"Runtime", "Program", "Outcome", "What happened"}), failures)))
    end
    local alone = sorted_keys(suite.not_standalone)
    if #alone > 0 then
        local items: {string} = {}
        for _, program in alone do
            table.insert(items, `<li>{code(program)}: {cut(suite.not_standalone[program], 200)}</li>`)
        end
        table.insert(out, details(`{#alone} programs that do not run standalone`, `<ul>{table.concat(items)}</ul>`))
    end
    return table.concat(out)
end

-- --------------------------------------------------------------------------
-- Runtimes and method

local function runtime_table(results: types.Results): string
    local lines: {string} = {}
    for _, runtime in results.runtimes do
        local source = runtime.source
        local where = code(source.url or source.path or "")
        local digest = source.sha256 or runtime.binary_sha256
        if digest ~= nil then
            where ..= small(`SHA-256 {code(digest)}`)
        end
        local embedded = runtime.embeds or ""
        local reported = escape(runtime.reported_version or "")
            .. (if embedded ~= "" then small(escape(embedded)) else "")
        local state = if runtime.status == "present" then "present" else `{runtime.status}: {escape(runtime.reason or "")}`
        local name = if runtime.role == "fino" then `Fino ({runtime.label})` else runtime.name
        table.insert(lines, tr(td(escape(name)), td(escape(runtime.role)), td(escape(runtime.version or "")),
            td(reported), td(where), td(state)))
    end
    return "<h2>Runtimes</h2>"
        .. plain_table(headings({"Runtime", "Role", "Pinned", "Binary reports", "Source", "State"}), lines)
end

local function averages(values: {number}): string
    local parts: {string} = {}
    for _, value in values do
        table.insert(parts, string.format("%.2f", value))
    end
    return table.concat(parts, ", ")
end

local function machine_load(machine: types.Machine): string
    local sampled = "The 1-minute load average was sampled before and after every measurement"
        .. ` ({text.grouped(machine.load_samples)} samples); its highest value was`
        .. string.format(" %.2f. ", machine.load_average_max)
    if machine.others_cores_max == nil then
        return sampled .. "What other processes used is not known: no cell was measured for 0.2 s or more, or this"
            .. " system has no /proc/stat."
    end
    return sampled .. "For each cell, the CPU time of the whole machine during its measurements, less that of the"
        .. " measured processes, is what other processes used: at most"
        .. string.format(" %.2f cores for any cell.", machine.others_cores_max)
        .. ` A cell is marked as measured on a busy machine above {words.cores(machine.busy_share * machine.cores)}`
        .. ` ({text.whole_percent(machine.busy_share)} of the machine); {machine.busy_cells} cells are.`
end

local function yields_item(results: types.Results, names: {[string]: string}): string
    local parts: {string} = {}
    for _, id in json.keys(results.task_yields) do
        local choice = results.task_yields[id]
        local caveat = if choice.note ~= "" then ` ({escape(choice.note)})` else ""
        table.insert(parts, `{escape(names[id] or id)} {code(choice.code)}{caveat}`)
    end
    return "In the tasks rows every task yields to the scheduler twice. Each runtime uses"
        .. ` {escape(results.task_yield_rule)}. Two probes decide which yields qualify, the same for`
        .. " every runtime: three traced tasks must take turns at each yield, and a 5 ms timer set before"
        .. " a task yields in a loop for 0.2 s must fire during the loop. <code>yield_candidates.luau</code>"
        .. " measures every candidate, and the scoreboard repeats both probes for the chosen yield before"
        .. ` it times a row. {table.concat(parts, "; ")}.`
end

local function strictness_item(name: string, strictness: types.Strictness, names: {[string]: string}): string
    local accepts: {string} = {}
    for _, id in strictness.accepts do
        table.insert(accepts, escape(names[id] or id))
    end
    local rejects: {string} = {}
    for _, id in json.keys(strictness.rejects) do
        local reason = strictness.rejects[id]:split(" stack traceback")[1]
        table.insert(rejects, `{escape(names[id] or id)} ({cut(reason, 160)})`)
    end
    local accepted = if #accepts > 0 then table.concat(accepts, ", ") else "none"
    local rejected = if #rejects > 0 then table.concat(rejects, "; ") else "none"
    return `{code(name)} as published has {strictness.integers} integers above 2^53 − 1,`
        .. " which a double cannot hold exactly. The rows measure a copy in which those integers are cut"
        .. " to their first 15 digits, the same file for every runtime (SHA-256"
        .. ` {code(strictness.measured_sha256)}). Strictness, not ranked: the published`
        .. ` file is accepted by {accepted}; it is rejected by {rejected}.`
end

local function method(results: types.Results): string
    local machine, settings = results.machine, results.settings
    local techempower = results.references.techempower
    local names = words.titles(results.runtimes)
    local memory = ""
    if machine.memory_bytes ~= nil then
        memory = string.format(", %.0f GiB memory", machine.memory_bytes / 2 ^ 30)
    end
    local items = {
        `Machine: {escape(machine.cpu or "unknown CPU")}, {machine.cores} cores{memory}, Linux`
            .. ` {escape(machine.kernel)}. Load average at start {averages(machine.load_average_at_start)};`
            .. ` at end {averages(machine.load_average_at_end)}.`,
        machine_load(machine),
        `Tools: {escape(machine.hyperfine or "hyperfine not found")}; {escape(machine.wrk or "wrk not found")}.`,
        "Within a row the runtimes take turns: every repetition runs each runtime once before the next repetition"
            .. " starts, and the starting runtime rotates.",
        "Each cell shows the median. The spread is the interquartile range, or the full range below four samples."
            .. " <b>1st</b> is the best median among Fino and the contenders; reference columns are compared with it"
            .. " but do not lead. “Within 5%” means the median is at most 1.05 times worse than first. “Within noise”"
            .. " means the spread overlaps the leader's.",
        "A runtime that fails or times out in any run of a row has no result on that row and is not ranked there;"
            .. " the runs it did complete are discarded. On the Luau benchmark suite that holds for every compared"
            .. " program.",
        "A cell is a time only if the program's answer was checked: the hello text, the numeric results, every HTTP"
            .. " response, the JSON round trip against the input, the bytes on disk, the entry and process counts.",
        "HTTP follows the TechEmpower FrameworkBenchmarks plaintext and JSON serialization requirements"
            .. ` ({code(techempower.repository)} at {code(techempower.commit:sub(1, 12))}):`
            .. " fixed body, Content-Type, Server and Date headers, Content-Length or Transfer-Encoding, and a JSON"
            .. " object built per request. The load is wrk without pipelining, from the same machine. Every cell shows"
            .. " its socket errors (failed connects, reads and writes, and timeouts) as a share of the requests of all"
            .. ` its runs together. A cell in which that share exceeds {text.whole_percent(results.http_error_limit)}`
            .. " keeps its number, greyed, and is not ranked; one run alone never decides.",
        `Run counts (launches × runs): single-program rows {settings.reps}; start`
            .. ` {settings.start_rounds}×{settings.start_runs}; HTTP {settings.http_runs}×{settings.http_seconds} s;`
            .. string.format(" tasks %d, with a %g s limit; Luau suite", settings.task_reps, settings.task_timeout)
            .. ` {settings.bench_launches}×{settings.bench_inner_runs}.`,
    }
    if next(results.task_yields) ~= nil then
        table.insert(items, yields_item(results, names))
    end
    for _, name in json.keys(results.json_strictness) do
        table.insert(items, strictness_item(name, results.json_strictness[name], names))
    end
    for _, runtime in results.runtimes do
        if runtime.baseline then
            table.insert(items, `{escape(names[runtime.id])} was named as the baseline with <code>--baseline</code>: a`
                .. " reference build that is not under test. It alone among the Fino columns can have a known failure.")
            break
        end
    end
    for _, note in results.notes do
        table.insert(items, escape(note))
    end
    return `<h2>Method</h2><ul><li>{table.concat(items, "</li><li>")}</li></ul>`
end

-- --------------------------------------------------------------------------
-- The page

local function busy_banner(machine: types.Machine): string
    local parts: {string} = {}
    if machine.busy_cells > 0 then
        local cells = if machine.busy_cells == 1 then "1 cell was" else `{machine.busy_cells} cells were`
        table.insert(parts, `{cells} measured while other processes used more than`
            .. ` {words.cores(machine.busy_share * machine.cores)}, up to`
            .. string.format(" %.1f; those cells are marked", machine.others_cores_max or 0))
    end
    if machine.load_average_max > machine.cores then
        table.insert(parts, string.format("the 1-minute load average reached %.2f on %d cores", machine.load_average_max,
            machine.cores))
    end
    return `<div class="banner"><b>Busy machine.</b> During this run {table.concat(parts, " and ")}.`
        .. " Treat the numbers as noisy.</div>"
end

local function banners(results: types.Results): string
    local out: {string} = {}
    if results.mode == "quick" then
        table.insert(out, '<div class="banner"><b>Smoke test.</b> This page comes from <code>--quick</code>: one short run'
            .. " per cell. It shows that every program works; the numbers are not measurements to quote.</div>")
    end
    if results.machine.busy then
        table.insert(out, busy_banner(results.machine))
    end
    local count = #results.unexpected_failures
    if count > 0 then
        local problems: {string} = {}
        for _, problem in results.unexpected_failures do
            table.insert(problems, `<li>{cut(problem, 400)}</li>`)
        end
        table.insert(out, `<div class="banner bad"><b>{text.plural(count, "problem")}.</b> The command exited non-zero:`
            .. " a failure or a timeout that <code>manifest.json</code> does not list for that runtime, a Fino cell"
            .. ` that is not ranked, or a listed failure that did not happen.<ul>{table.concat(problems)}</ul></div>`)
    end
    local absent: {string} = {}
    for _, runtime in results.runtimes do
        if runtime.status ~= "present" then
            table.insert(absent,
                `<li>{escape(runtime.name)} {escape(runtime.version or "")}: {escape(runtime.reason or "")}</li>`)
        end
    end
    if #absent > 0 then
        table.insert(out, `<div class="banner"><b>Not in this run.</b><ul>{table.concat(absent)}</ul></div>`)
    end
    return table.concat(out)
end

local TEMPLATE = [[<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Luau runtime scoreboard</title>
<style>{style}</style>
</head>
<body>
<main>
<header>
<div>
<h1>Luau runtime scoreboard</h1>
<p class="muted">Fino against the other standalone Luau runtimes, with Bun, Node.js, LuaJIT and the stock
<code>luau</code> CLI as reference columns. Generated {generated} UTC in
{minutes} min {seconds} s.</p>
</div>
<button id="theme" type="button">Dark theme</button>
</header>
{banners}
{tiles}
<h2>Scoreboard</h2>
<p class="muted">Median per cell; the bar is the cell's share of the leader's result. Hover a cell for its spread.</p>
{table}
{failures}
{distance}
{suite}
{runtimes}
{method}
</main>
<script>{script}</script>
</body>
</html>
]]

local function render(results: types.Results): string
    local runtimes = words.columns(results)
    local view: View = {results = results, runtimes = runtimes, names = words.titles(runtimes)}
    for _, runtime in runtimes do
        if runtime.role == "reference" then
            view.first_reference = runtime.id
            break
        end
    end
    return text.fill(TEMPLATE, {
        style = assets.STYLE,
        script = assets.SCRIPT,
        generated = escape((results.generated_at:sub(1, 16):gsub("T", " "))),
        minutes = tostring(results.duration_seconds // 60),
        seconds = tostring(results.duration_seconds % 60),
        banners = banners(results),
        tiles = tiles(view),
        table = main_table(view),
        failures = failure_list(view),
        distance = distance_table(view),
        suite = luau_bench(view),
        runtimes = runtime_table(results),
        method = method(results),
    })
end

return {render = render}
