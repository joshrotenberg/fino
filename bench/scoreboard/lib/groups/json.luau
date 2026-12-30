--!strict
-- JSON: decode and encode three documents with each runtime's built-in module.
local fetch = require("../fetch")
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local json = require("@fino/json")
local measure = require("../measure")
local ordered = require("../ordered-json")
local rows = require("../rows")
local runtimes = require("../runtimes")
local system = require("../system")
local text = require("../text")
local types = require("../types")

local DOCUMENTS = {"canada.json", "citm_catalog.json", "twitter.json"}
local SAFE_INTEGER = "9007199254740991" -- 2^53 - 1: a double holds it and every smaller one exactly

-- Compare a re-encoded document with the original, allowing what Lua tables
-- cannot express: an empty array may come back as an empty object, and an
-- object member whose value is null may be dropped.
local function json_equal(original: any, produced: any): boolean
    if type(original) == "number" and type(produced) == "number" then
        return math.abs(original - produced) <= 1e-12 * math.max(math.abs(original), math.abs(produced))
    elseif type(original) ~= "table" or type(produced) ~= "table" then
        return original == produced
    elseif next(original) == nil and next(produced) == nil then
        return true
    elseif json.is_array(original) ~= json.is_array(produced) then
        return false
    elseif json.is_array(original) then
        if #original ~= #produced then
            return false
        end
        for index, value in original do
            if not json_equal(value, produced[index]) then
                return false
            end
        end
        return true
    end
    for key, value in original do
        local found = produced[key]
        if not (found == nil and value == json.null) and (found == nil or not json_equal(value, found)) then
            return false
        end
    end
    for key in produced do
        if original[key] == nil then
            return false
        end
    end
    return true
end

local function is_safe(digits: string): boolean
    digits = digits:gsub("^0+", "")
    return #digits < #SAFE_INTEGER or (#digits == #SAFE_INTEGER and digits <= SAFE_INTEGER)
end

-- Cut every integer literal beyond 2^53 - 1 to its first 15 digits. Returns
-- the new text and how many literals were cut.
--
-- Nothing else in the text changes: strings, including strings of digits, are
-- skipped, and numbers with a fraction or an exponent are left as they are.
-- The result is a document every runtime can hold exactly, whichever way it
-- stores numbers, so the row measures the same work for all of them.
local function shorten_integers(document: string): (string, number)
    local parts: {string} = {}
    local cut, copied, at = 0, 1, 1
    while true do
        local found = document:find('["%d]', at)
        if found == nil then
            table.insert(parts, document:sub(copied))
            return table.concat(parts), cut
        end
        local start = found :: number
        if document:byte(start) == 34 then
            local stop = start + 1
            while true do
                local special = document:find('["\\]', stop) or #document
                stop = special + 1
                if document:byte(special) ~= 92 then
                    break
                end
                stop += 1 -- the escaped character
            end
            at = stop
        else
            local _, last = document:find("^%d+", start)
            local stop = last :: number
            local _, fraction = document:find("^%.%d+", stop + 1)
            local _, exponent = document:find("^[eE][+-]?%d+", (fraction or stop) + 1)
            if fraction == nil and exponent == nil and not is_safe(document:sub(start, stop)) then
                table.insert(parts, document:sub(copied, start + 14))
                copied = stop + 1
                cut += 1
            end
            at = (exponent or fraction or stop) + 1
        end
    end
end

-- Which runtimes take the document as published, large integers and all. This
-- is a note, not a row: nothing here is timed, ranked or counted as a failure.
-- A runtime may refuse an integer it cannot hold exactly, or read it as the
-- nearest double; both are defensible.
local function strictness(run: measure.Run, name: string, original: string, cut: number, sha256: string,
    outputs: string): types.Strictness
    local accepts: {string} = {}
    local rejects: {[string]: string} = {}
    local rejecting: {string} = {}
    for _, runtime in run.runtimes do
        local script = runtimes.find_program(run.ctx, runtime, run.stage, "json")
        if script == nil then
            continue
        end
        local outcome = runtimes.run(run.launcher, runtime, script,
            {original, `{outputs}/{runtime.id}-original-{name}`, 1}, run.settings.timeout, run.stage)
        if outcome.status == "ok" then
            table.insert(accepts, runtime.id)
        else
            table.insert(rejecting, runtime.id)
            rejects[runtime.id] = outcome.reason
        end
    end
    return {
        integers = cut, measured_sha256 = sha256, accepts = ordered.array(accepts),
        rejects = ordered.ordered(rejects, rejecting),
    }
end

-- The file the runtimes are measured on, and what is wrong with it. Every
-- runtime gets the same copy, with the integers no double holds exactly cut
-- short; the manifest pins what that copy must be.
type Document = {path: string, contents: string, cut: number, sha256: string}

local function measured_document(run: measure.Run, name: string, outputs: string): (Document?, string?)
    local spec = run.manifest.data[name]
    local original, problem = fetch.fetch_data(run.cache, name, spec)
    if original == nil then
        return nil, `{name} is unavailable: {problem}`
    end
    local contents, cut = shorten_integers(fs.read(run.ctx, original))
    local document: Document = {path = original, contents = contents, cut = cut, sha256 = hash.sha256(contents)}
    if cut > 0 then
        local pinned = spec.safe_integers
        if pinned == nil or pinned.cut ~= cut or pinned.sha256 ~= document.sha256 then
            local wanted = if pinned then `{pinned.cut} cut and SHA-256 {pinned.sha256}` else "no such copy"
            return nil, `the copy of {name} with its large integers cut short has {cut} cut and SHA-256`
                .. ` {document.sha256}, and manifest.json pins {wanted}`
        end
        document.path = `{outputs}/safe-integers-{name}`
        fs.write(run.ctx, document.path, contents)
    end
    return document, nil
end

local function group(run: measure.Run)
    local ctx, settings = run.ctx, run.settings
    local iterations = settings.json_iterations
    local outputs = `{run.work}/json`
    fs.mkdir(ctx, outputs)
    local function rate(seconds: number, values: {[string]: string}): number
        return assert(tonumber(values.bytes)) * iterations / 1e6 / math.max(seconds, 1e-9)
    end
    for _, name in DOCUMENTS do
        local stem = name:gsub("%.json$", "")
        local detail = `{text.plural(iterations, "pass")} per launch, median of {text.plural(settings.reps, "launch")};`
            .. " MB of input per second"
        local decode = measure.add_row(run, rows.new(`json-{stem}-decode`, "json", `Decode {name}`, "MB/s", "higher", detail))
        local encode = measure.add_row(run, rows.new(`json-{stem}-encode`, "json", `Encode {name}`, "MB/s", "higher", detail))
        local document, problem = measured_document(run, name, outputs)
        if document == nil then
            table.insert(run.problems, problem or "")
            measure.skip(run, {decode, encode}, problem or "")
            continue
        end
        if document.cut > 0 then
            for _, row in {decode, encode} do
                row.detail = `{document.cut} integers above 2^53 − 1 cut to 15 digits; {row.detail}`
            end
        end
        local original = json.decode(document.contents)
        local function output_of(runtime: types.Runtime): string
            return `{outputs}/{runtime.id}-{name}`
        end
        measure.program(run, {
            name = "json",
            args = function(runtime)
                return {document.path, output_of(runtime), iterations}
            end,
            metrics = {
                {row = decode, key = "decode_seconds", convert = rate},
                {row = encode, key = "encode_seconds", convert = rate},
            },
            expect = {bytes = tostring(#document.contents)},
            reps = settings.reps,
            timeout = settings.timeout,
            check = function(runtime)
                local ok, produced = system.try(ctx, function()
                    return json.decode(fs.read(ctx, output_of(runtime)))
                end)
                if not ok then
                    return `re-encoded output is not readable JSON: {text.failure_message(produced)}`
                end
                return if json_equal(original, produced) then nil else "re-encoded output differs from the input document"
            end,
        })
        if document.cut > 0 then
            run.json_strictness[name] = strictness(run, name, `{run.cache.directory}/data/{name}`, document.cut,
                document.sha256, outputs)
        end
    end
end

return {DOCUMENTS = DOCUMENTS, json_equal = json_equal, shorten_integers = shorten_integers, group = group}
