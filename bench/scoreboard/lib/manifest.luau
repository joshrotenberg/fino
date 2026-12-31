--!strict
-- The manifest's expected failures: what an entry may say, which cells it
-- applies to, and what it does to a cell. README.md, "Failures and timeouts",
-- has the rules.
local json = require("./ordered-json")
local regex = require("@fino/regex")
local text = require("./text")
local types = require("./types")

local BASELINE = "baseline-fino" -- the name an entry uses for the `--baseline` column
local FIELDS = {"row", "runtime", "status", "match", "reason"}

-- A shell wildcard (`*`, `?`, `[abc]`, `[!abc]`) as a Luau pattern.
local function wildcard_pattern(wildcard: string): string
    local parts = {"^"}
    local at = 1
    while at <= #wildcard do
        local character = wildcard:sub(at, at)
        local set = if character == "[" then wildcard:match("^%[(!?%]?[^%]]*)%]", at) else nil
        if character == "*" then
            table.insert(parts, ".*")
        elseif character == "?" then
            table.insert(parts, ".")
        elseif set ~= nil then
            table.insert(parts, "[" .. set:gsub("[%%^]", "%%%0"):gsub("^!", "^") .. "]")
            at += #set + 1
        else
            table.insert(parts, if character:find("%w") then character else "%" .. character)
        end
        at += 1
    end
    table.insert(parts, "$")
    return table.concat(parts)
end

-- The entry for this row and runtime, if any. A pinned runtime is found by its
-- id. A Fino column has no entry and is never excused, with one exception: the
-- column `--baseline` names, which is not under test, gets the entries written
-- for `baseline-fino`.
local function expectation_for(entries: {types.Expectation}, row: string, runtime: types.Runtime): types.Expectation?
    local name: string? = runtime.id
    if runtime.role == "fino" then
        name = if runtime.baseline then BASELINE else nil
    end
    for _, entry in entries do
        if entry.runtime == name and row:find(wildcard_pattern(entry.row)) then
            return entry
        end
    end
    return nil
end

local function entry_problem(entry: {[string]: any}, runtimes: {[string]: any}): string?
    local runtime: any = entry.runtime
    if not (entry.row and runtime and entry.status and entry.reason) then
        return "needs row, runtime, status and reason"
    elseif runtimes[runtime] == nil and runtime ~= BASELINE then
        return `the runtime must be a pinned runtime or \`{BASELINE}\`; a Fino column under test is never excused`
    elseif entry.status ~= "failed" and entry.status ~= "timeout" then
        return "status must be `failed` or `timeout`"
    end
    local unknown: {string} = {}
    for _, key in json.keys(entry) do
        if not table.find(FIELDS, key) then
            table.insert(unknown, key)
        end
    end
    if #unknown > 0 then
        return `unknown keys: {table.concat(unknown, ", ")}`
    end
    local ok, failure = pcall(regex.find, entry.match or "", "")
    return if ok then nil else `\`match\` is not a regular expression: {text.failure_message(failure)}`
end

-- What is wrong with the manifest's expected-failure entries.
local function problems(manifest: {runtimes: {[string]: any}, expected_failures: {any}?}): {string}
    local found: {string} = {}
    for _, entry in manifest.expected_failures or {} do
        local problem = entry_problem(entry, manifest.runtimes)
        if problem ~= nil then
            table.insert(found, `expected_failures entry for {entry.row} / {entry.runtime}: {problem}`)
        end
    end
    return found
end

-- True when a failure is the one the entry describes: the same outcome, and a
-- reason that contains the entry's `match` when it has one.
local function matches(entry: types.Expectation, status: string, reason: string): boolean
    return entry.status == status and (entry.match == nil or regex.find(entry.match, reason) ~= nil)
end

export type Judged = {
    status: string, reason: string?, expected: string?, expected_differs: string?, stale_expectation: string?,
}

-- Label a cell, or a suite failure, against its entry.
--
-- `expected`: it failed the way the entry says. `expected_differs`: it failed,
-- but not that way, so the failure counts as unexpected. `stale_expectation`:
-- the cell has a result. A listed failure that does not happen is a problem of
-- its own: the entry would otherwise stay and excuse a later regression.
local function judge(cell: Judged, entry: types.Expectation?)
    if entry == nil then
        return
    elseif cell.status == "failed" or cell.status == "timeout" then
        if matches(entry, cell.status, cell.reason or "") then
            cell.expected = entry.reason
        else
            cell.expected_differs = entry.reason
        end
    elseif cell.status == "ok" or cell.status == "unranked" then
        cell.stale_expectation = entry.reason
    end
end

-- A failure or a timeout that the manifest does not list as known.
local function is_unexpected(cell: Judged): boolean
    return (cell.status == "failed" or cell.status == "timeout") and cell.expected == nil
end

local function stale_problem(reason: string): string
    return `manifest.json lists a known failure here ({reason}), but it did not happen; remove the entry`
end

-- Why this cell makes the run exit non-zero, or nil. An unlisted failure or
-- timeout does, for every runtime, and so does a listed failure that did not
-- happen. A cell that is not ranked for its socket errors does when it is a
-- Fino column: a rival's dropped connections are the rival's, Fino's are a defect.
local function cell_problem(cell: Judged, role: types.Role?): string?
    if is_unexpected(cell) then
        return `{cell.status}: {cell.reason}`
    elseif cell.stale_expectation ~= nil then
        return stale_problem(cell.stale_expectation)
    elseif cell.status == "unranked" and role == "fino" then
        return `not ranked: {cell.reason}`
    end
    return nil
end

return {
    BASELINE = BASELINE,
    wildcard_pattern = wildcard_pattern,
    expectation_for = expectation_for,
    problems = problems,
    matches = matches,
    judge = judge,
    is_unexpected = is_unexpected,
    stale_problem = stale_problem,
    cell_problem = cell_problem,
}
