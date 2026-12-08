--!strict
local io = require("@fino/io-types")
local process = require("@fino/process")
local array = require("@fino/array")

export type Row = {path: string, change: string, from: string?}
export type Groups = {[string]: {Row}}
export type Args = process.Args
export type Context = io.OutputContext & process.Context

local function read(ctx: process.Context, root: string): string
    local result = process.run(
        ctx,
        {"git", "--no-optional-locks", "status", "--porcelain=v2", "-z", "--untracked-files=all", "--renames"},
        {cwd = root}
    )
    if result.status ~= 0 then
        error("git status exited " .. result.status .. ": " .. (result.stderr or ""))
    end
    return assert(result.stdout, "git status output was not captured")
end

local tracked = "^. ([.MTADRCU][.MTADRCU]) ([NS][.C][.M][.U])"
local mode = " [0-7][0-7][0-7][0-7][0-7][0-7]"
local object = " [0-9a-f]+"
local ordinary = tracked .. string.rep(mode, 3) .. string.rep(object, 2)
local headers: {[string]: string} = {
    ["1"] = ordinary .. " ()",
    ["2"] = ordinary .. " [RC](%d+) ()",
    u = tracked .. string.rep(mode, 4) .. string.rep(object, 3) .. " ()",
}

local function statusAndPathStart(record: string, tag: string): (string, number)
    if tag == "?" or tag == "!" then
        assert(string.sub(record, 2, 2) == " ", "malformed Git status record")
        return tag, 3
    end
    local header = assert(headers[tag], "unknown Git status record")
    local change, submodule, positionOrScore, renamePosition = string.match(record, header)
    assert(type(change) == "string" and type(submodule) == "string", "malformed Git status record")
    assert(submodule == "N..." or string.sub(submodule, 1, 1) == "S", "invalid Git submodule state")
    local start = positionOrScore
    if tag == "2" then
        local score = tonumber(positionOrScore)
        assert(score and score <= 100, "invalid Git rename score")
        start = renamePosition
    end
    assert(type(start) == "number", "malformed Git status record")
    return change, start
end

-- Porcelain v2 -z separates records and the two rename paths with NUL.
local function parse(data: string): {Row}
    local records = string.split(data, "\0")
    assert(records[#records] == "", "unterminated Git status record")

    local rows: {Row} = {}
    local i = 1
    while i < #records do
        local record = records[i]
        local tag = string.sub(record, 1, 1)
        i += 1
        if tag ~= "#" then
            local change, start = statusAndPathStart(record, tag)
            local path = string.sub(record, start)
            assert(path ~= "", "missing Git status path")
            local row: Row = {path = path, change = change}
            if tag == "2" then
                assert(i < #records and records[i] ~= "", "missing Git rename source")
                row.from = records[i]
                i += 1
            end
            table.insert(rows, row)
        end
    end
    return rows
end

local function directory(row: Row): string
    local path = string.gsub(row.path, "/+$", "")
    return string.match(path, "^(.+)/[^/]+$") or "."
end

local function escaped(path: string): string
    return (string.gsub(path, "[^A-Za-z0-9._/%-]", function(byte: string)
        return string.format("%%%02X", string.byte(byte))
    end))
end

local function byPath(a: Row, b: Row): boolean
    return a.path < b.path
end

local function format(groups: Groups): string
    local directories: {string} = {}
    for group in next, groups do
        table.insert(directories, group)
    end
    if #directories == 0 then
        return "clean"
    end
    table.sort(directories)

    local lines: {string} = {}
    for _, group in ipairs(directories) do
        table.insert(lines, escaped(group) .. "/")
        for _, row in ipairs(array.sort(byPath, groups[group])) do
            local origin = if row.from then " <- " .. escaped(row.from) else ""
            table.insert(lines, "  " .. row.change .. " " .. escaped(row.path) .. origin)
        end
    end
    return table.concat(lines, "\n")
end

return {read = read, parse = parse, directory = directory, format = format}
