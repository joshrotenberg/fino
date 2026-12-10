--!strict
local fs = require("@fino/fs")
local fsTypes = require("@fino/fs-types")
local path = require("@fino/path")
local io = require("@fino/io")
local ioTypes = require("@fino/io-types")
local json = require("@fino/json")
local summary = require("./file-summary/main")
local types = require("./file-summary/types")

local function files(ctx: types.Context, argv: types.Paths): types.Paths
    assert(#argv == 1, "files expects one directory")
    local directory = argv[1]
    local result: types.Paths = {}
    for _, entry in fs.list(ctx, directory) do
        if entry.kind == "file" then
            table.insert(result, path.join(ctx, directory, entry.name))
        end
    end
    return json.array(result)
end

local function stats(ctx: fsTypes.Context, filenames: types.Paths)
    local report = summary.report(ctx, filenames)
    return {files = json.array(report.files), totals = {bytes = report.bytes, lines = report.lines, words = report.words}}
end

local function write(ctx: ioTypes.OutputContext, value: unknown)
    io["write-line"](ctx, json.encode(value))
end

local function main(ctx: types.Context, argv: types.Paths)
    local result = stats(ctx, files(ctx, argv))
    write(ctx, result)
    return result
end

return {
    main = main,
    tasks = {
        files = function(ctx: types.Context, argv: types.Paths)
            local result = files(ctx, argv)
            write(ctx, result)
            return result
        end,
        stats = function(ctx: types.ReportContext, argv: types.Paths)
            local result = stats(ctx, argv)
            write(ctx, result)
            return result
        end,
        report = main,
    },
}
