--!strict
-- What the tests share: columns, cells, a quiet context and a deep comparison.
local fs = require("@fino/fs")
local json = require("../lib/ordered-json")
local rows = require("../lib/rows")
local system = require("../lib/system")
local task = require("@fino/task")
local test = require("@fino/test")
local text = require("../lib/text")
local types = require("../lib/types")

local HERE = (debug.info(1, "s"):match("^(.*)/tests/") or "..") -- bench/scoreboard

local function column(id: string, role: types.Role?, baseline: boolean?): types.Runtime
    local own: types.Role = role or "contender"
    return {
        id = id, name = id, version = "1", role = own, family = "luau", binary = "/nonexistent",
        command = {"{bin}", "{script}"}, programs = {id}, env = {}, baseline = baseline == true,
        info = {id = id, name = id, role = own, family = "luau", source = {path = "/nonexistent"}, status = "present"},
    }
end

local function ok(median: number, low: number?, high: number?, n: number?): types.Cell
    return {
        status = "ok", n = n or 5, median = median, low = low or median, high = high or median, min = median, max = median,
    }
end

-- The value with every object's keys in one order, so that equal values have
-- equal JSON.
local function canonical(value: any): any
    if type(value) ~= "table" or json.is_array(value) or #value > 0 then
        if type(value) ~= "table" then
            return value
        end
        local items: {any} = {}
        for _, item in value do
            table.insert(items, canonical(item))
        end
        return json.array(items)
    end
    local names: {string} = {}
    local copy: {[string]: any} = {}
    for name, item in value do
        table.insert(names, name)
        copy[name] = canonical(item)
    end
    if #names == 0 then
        return json.array({})
    end
    table.sort(names)
    return json.ordered(copy, names)
end

-- `test.equal` compares tables by identity. This compares what is in them; an
-- empty list and an empty object count as the same.
local function same(actual: any, expected: any)
    test.equal(json.encode(canonical(actual), 0), json.encode(canonical(expected), 0))
end

local function near(actual: number?, expected: number)
    local value = assert(actual, "there is no number")
    assert(math.abs(value - expected) <= 1e-7 * math.max(1, math.abs(expected)), `{value} is not {expected}`)
end

local function contains(value: string?, part: string)
    assert(value ~= nil and value:find(part, 1, true), `"{part}" is not in: {text.excerpt(value or "(nothing)", 600)}`)
end

local function lacks(value: string, part: string)
    assert(not value:find(part, 1, true), `"{part}" is in: {text.excerpt(value, 600)}`)
end

-- A context whose output goes into `lines`.
local function quiet(ctx: any): (system.Context, {string})
    local lines: {string} = {}
    local function keep(line: string)
        table.insert(lines, line)
    end
    local copy = table.clone(ctx)
    copy.io = table.clone(ctx.io)
    copy.io.write_line = keep
    copy.io.write_error_line = keep
    return copy, lines
end

local function with_directory(ctx: system.Context, body: (string) -> ())
    task.scope(ctx, function(scope)
        body(fs.temp_dir(ctx, scope, nil))
    end)
end

local function read(ctx: system.Context, file: string): string
    return fs.read(ctx, `{HERE}/{file}`)
end

local function read_json(ctx: system.Context, file: string): any
    return json.decode(read(ctx, file))
end

local function names_in(ctx: system.Context, directory: string): {string}
    local names: {string} = {}
    for _, entry in fs.list(ctx, directory) do
        table.insert(names, entry.name)
    end
    table.sort(names)
    return names
end

-- One sample, with what an HTTP run counts beside it.
export type Sample = number | {rate: number, errors: number, responses: number}
export type Outcome = {samples: {Sample}?, status: string?, reason: string?}

local function samples(...: Sample): Outcome
    return {samples = {...}}
end

local function outcome(status: string, reason: string): Outcome
    return {status = status, reason = reason}
end

-- Put the outcomes into a row, in the order of `order`.
local function feed(row: rows.Collector, order: {string}, outcomes: {[string]: Outcome})
    for _, id in order do
        local given = outcomes[id]
        if given == nil then
            continue
        elseif given.status ~= nil then
            rows.mark(row, id, given.status, given.reason or "")
        end
        for _, sample in given.samples or {} do
            if type(sample) == "number" then
                rows.add(row, id, sample)
            else
                rows.add(row, id, sample.rate, {socket_errors = sample.errors, responses = sample.responses})
            end
        end
    end
end

return {
    HERE = HERE, column = column, ok = ok, same = same, near = near, contains = contains, lacks = lacks, quiet = quiet,
    with_directory = with_directory, read = read, read_json = read_json, names_in = names_in, samples = samples,
    outcome = outcome, feed = feed, starts_with = text.starts_with,
}
