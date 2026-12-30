--!strict
-- Decide whether a nightly scoreboard run of main shows anything new.
--
--     fino bench/scoreboard/known_main.luau OUT/results.json --fino LABEL --exit-status N
--
-- The nightly job gives scoreboard.luau the build of main as a column under
-- test, so the scoreboard exits 1 for as long as main fails any row. This
-- script makes that job's status mean something. It compares the problems of
-- the run with known-main.json and exits
--
--   0  when every problem of the run is a failure of the main column that
--      known-main.json lists, and every listed failure happened;
--   1  when the run has any other problem (in any column), when a listed
--      failure no longer happens (remove its entry), when the scoreboard's own
--      exit status was neither 0 nor 1, or when known-main.json or the
--      arguments are not usable.
--
-- It prints a Markdown summary with the list, for the job summary.
--
-- known-main.json is separate from manifest.json. It is read only here, after
-- the run: it changes no cell, no ranking and no exit status of the
-- scoreboard, and it never applies to another --fino column.
local command = require("./lib/command")
local fs = require("@fino/fs")
local io = require("@fino/io")
local json = require("./lib/ordered-json")
local system = require("./lib/system")
local text = require("./lib/text")
local types = require("./lib/types")

local HERE = debug.info(1, "s"):match("^(.*)/") or "."
local KEYS = {"match", "removed_by", "row", "status"}

export type Known = {row: string, status: string, match: string, removed_by: string}
export type Tonight = {entry: Known, tonight: string, fine: boolean}

local function entry_problems(entry: any): {string}
    local names = if type(entry) == "table" then json.keys(entry) else {}
    table.sort(names)
    if table.concat(names, " ") ~= table.concat(KEYS, " ") then
        return {`the keys must be exactly {table.concat(KEYS, ", ")}`}
    end
    local problems: {string} = {}
    for _, key in KEYS do
        if type(entry[key]) ~= "string" or text.trim(entry[key]) == "" then
            table.insert(problems, "every value must be a non-empty string")
            break
        end
    end
    if entry.status ~= "failed" and entry.status ~= "timeout" then
        table.insert(problems, "`status` must be `failed` or `timeout`")
    end
    return problems
end

-- What is wrong with the content of known-main.json.
local function known_problems(document: any): {string}
    if type(document) ~= "table" or type(document.known) ~= "table" or not json.is_array(document.known) then
        return {"it must be an object with a `known` list"}
    end
    local problems: {string} = {}
    local seen: {[any]: boolean} = {}
    for index, entry in document.known :: {any} do
        local wrong = entry_problems(entry)
        if type(entry) == "table" and entry.row ~= nil then
            if seen[entry.row] then
                table.insert(wrong, `the row {entry.row} is listed twice`)
            end
            seen[entry.row] = true
        end
        for _, problem in wrong do
            table.insert(problems, `entry {index}: {problem}`)
        end
    end
    return problems
end

local function line_of(cell: types.ProblemCell): string
    return `{cell.row} / {cell.runtime}: {cell.problem}`
end

-- What a known entry's row did tonight, and whether the list expects it.
local function tonight(entry: Known, cell: types.ProblemCell?, measured: boolean): Tonight
    if cell ~= nil then
        if cell.status == entry.status and cell.problem:find(entry.match, 1, true) then
            return {entry = entry, tonight = "fails as listed", fine = true}
        end
        return {entry = entry, tonight = `fails another way: {cell.problem}`, fine = false}
    end
    local what = if measured then "no longer fails: remove this entry from known-main.json" else "the row was not measured"
    return {entry = entry, tonight = what, fine = false}
end

-- Compare a run with the list. Returns the known entries with what happened to
-- each, and the reasons the nightly job must fail.
local function judge(results: types.Results, known: {Known}, label: string, exit_status: number): ({Tonight}, {string})
    local id = `fino-{label}`
    local column: types.RuntimeInfo? = nil
    for _, runtime in results.runtimes or {} do
        column = if runtime.id == id then runtime else column
    end
    if column == nil then
        return {}, {`the run has no Fino column labelled {label}`}
    end
    local wrong: {string} = {}
    if column.baseline then
        table.insert(wrong,
            `the column {label} was run with --baseline, which excuses its failures before this check sees them`)
    end
    if exit_status ~= 0 and exit_status ~= 1 then
        table.insert(wrong, `scoreboard.luau exited {exit_status}: the run itself did not work`)
    end
    if #(results.rows or {}) == 0 then
        table.insert(wrong, "results.json has no rows: the run measured nothing")
    end
    local measured: {[string]: boolean} = {}
    for _, row in results.rows or {} do
        measured[row.id] = row.cells[id] ~= nil
    end
    local cells = results.problem_cells or {}
    local listed: {[types.ProblemCell]: boolean} = {}
    local lines: {[string]: boolean} = {}
    local report: {Tonight} = {}
    for _, entry in known do
        local found: types.ProblemCell? = nil
        for _, cell in cells do
            if cell.row == entry.row and cell.runtime == id then
                found = cell
                listed[cell] = true
            end
        end
        local result = tonight(entry, found, measured[entry.row] == true)
        table.insert(report, result)
        if not result.fine then
            table.insert(wrong, `{entry.row}: {result.tonight}`)
        end
    end
    for _, cell in cells do
        lines[line_of(cell)] = true
        if not listed[cell] then
            table.insert(wrong, `new: {line_of(cell)}`)
        end
    end
    local failures = results.unexpected_failures or {}
    for _, failure in failures do
        if not lines[failure] then
            table.insert(wrong, `new: {failure}`)
        end
    end
    if exit_status == 0 and #failures > 0 then
        table.insert(wrong, "scoreboard.luau exited 0, but results.json records problems")
    elseif exit_status == 1 and #failures == 0 then
        table.insert(wrong, "scoreboard.luau exited 1, but results.json records no problem")
    end
    return report, wrong
end

local function table_text(value: string): string
    return (value:gsub("|", "\\|"):gsub("\n", " "))
end

-- The Markdown summary.
local function summary(report: {Tonight}, wrong: {string}, label: string): string
    local lines = {"## Scoreboard: main against known-main.json", ""}
    if #wrong > 0 then
        table.insert(lines, `**Failed.** {text.plural(#wrong, "thing")} about the run of \`{label}\``
            .. " that known-main.json does not expect:")
        table.insert(lines, "")
        for _, reason in wrong do
            table.insert(lines, `- {table_text(reason)}`)
        end
    elseif #report > 0 then
        table.insert(lines, `**Passed.** The only problems of the run of \`{label}\` are the ones listed below.`)
    else
        table.insert(lines, `**Passed.** The run of \`{label}\` has no problem, and known-main.json lists none.`)
    end
    table.move({"", `Known failures of main ({#report}):`, ""}, 1, 3, #lines + 1, lines)
    if #report == 0 then
        table.insert(lines, "None.")
    else
        table.insert(lines, "| Row | Expected failure | Removed by | Tonight |")
        table.insert(lines, "| --- | --- | --- | --- |")
        for _, result in report do
            local entry = result.entry
            table.insert(lines, `| \`{entry.row}\` | {entry.status}: “{table_text(entry.match)}” |`
                .. ` {table_text(entry.removed_by)} | {table_text(result.tonight)} |`)
        end
    end
    return table.concat(lines, "\n")
end

local function read_json(ctx: system.Context, file: string): (boolean, any)
    return pcall(function(): any
        return json.decode(fs.read(ctx, file))
    end)
end

local function run(ctx: system.Context, parsed: command.Parsed): number
    local label: string, exit_status: number = parsed.values.fino, parsed.values.exit_status
    local ok, document = read_json(ctx, `{HERE}/known-main.json`)
    local problems = if ok then known_problems(document) else {`not readable: {text.failure_message(document)}`}
    if #problems > 0 then
        for _, problem in problems do
            io.write_error_line(ctx, `known-main.json: {problem}`)
        end
        return 2
    end
    local known: {Known} = document.known
    local readable, results = read_json(ctx, parsed.operands[1])
    local report: {Tonight}, wrong: {string} = {}, {}
    if readable then
        report, wrong = judge(results, known, label, exit_status)
    else
        for _, entry in known do
            table.insert(report, {entry = entry, tonight = "not known: the run left no results", fine = false})
        end
        wrong = {`scoreboard.luau exited {exit_status} and left no readable results.json`
            .. ` ({text.failure_message(results)})`}
    end
    io.write_line(ctx, summary(report, wrong, label))
    return if #wrong > 0 then 1 else 0
end

local KNOWN_MAIN: command.Command = {
    usage = "fino bench/scoreboard/known_main.luau RESULTS --fino LABEL --exit-status N",
    about = "Decide whether a nightly scoreboard run of main shows anything new.",
    options = {
        {name = "fino", kind = "text", required = true, value = "LABEL", help = "the label of the column that is main"},
        {name = "exit-status", kind = "integer", required = true, value = "N", help = "what scoreboard.luau exited with"},
    },
    operands = 1,
    run = run,
}

return {
    known_problems = known_problems, judge = judge, summary = summary, command = KNOWN_MAIN,
    main = command.main_of(KNOWN_MAIN),
}
