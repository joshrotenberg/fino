--!strict
local fs = require("@fino/fs")
local path = require("@fino/path")
local io = require("@fino/io")
local csv = require("@fino/csv")
local fsTypes = require("@fino/fs-types")
local types = require("./types")

export type Report = types.Row & {
    files: types.Rows,
    refresh: () -> Report,
    describe: () -> string,
    format: () -> string,
}

local function count(text: string, filename: string): types.Row
    local lines, words, inWord = 0, 0, false
    for index = 1, #text do
        local byte = string.byte(text, index)
        local space = byte == 32 or (byte >= 9 and byte <= 13)
        if byte == 10 then
            lines += 1
        end
        if not space and not inWord then
            words += 1
        end
        inWord = not space
    end
    if #text > 0 and text:sub(-1) ~= "\n" then
        lines += 1
    end
    return {file = filename, bytes = #text, lines = lines, words = words}
end

local function describe(row: types.Row): string
    return ("%s: %d bytes, %d lines, %d words"):format(row.file, row.bytes, row.lines, row.words)
end

local function report(ctx: fsTypes.Context, filenames: types.Paths): Report
    local rows: types.Rows = {}
    for _, filename in filenames do
        table.insert(rows, count(ctx.fs.read(filename), filename))
    end
    local workspace: Report
    local function refresh(): Report
        workspace.file = if #workspace.files == 1 then workspace.files[1].file else "TOTAL"
        workspace.bytes, workspace.lines, workspace.words = 0, 0, 0
        for _, row in workspace.files do
            workspace.bytes += row.bytes
            workspace.lines += row.lines
            workspace.words += row.words
        end
        return workspace
    end
    workspace = {
        files = rows, file = "TOTAL", bytes = 0, lines = 0, words = 0,
        refresh = refresh,
        describe = function()
            return describe(workspace)
        end,
        format = function()
            if #workspace.files == 1 then
                return describe(workspace)
            end
            local lines = {}
            for _, row in workspace.files do
                table.insert(lines, describe(row))
            end
            table.insert(lines, describe(workspace))
            return table.concat(lines, "\n")
        end,
    }
    return refresh()
end

local function printReport(ctx: types.ReportContext, files: types.Paths): Report
    local workspace = report(ctx, files)
    io["write-line"](ctx, workspace.format())
    return workspace
end

local function csvRow(label: string, row: types.Row): {string}
    return {label, tostring(row.bytes), tostring(row.lines), tostring(row.words)}
end

local function writeCsv(ctx: types.CsvReportContext, files: types.Paths): Report
    local workspace = report(ctx, files)
    local rows: csv.Rows = {{"file", "bytes", "lines", "words"}}
    for _, row in workspace.files do
        table.insert(rows, csvRow(row.file, row))
    end
    table.insert(rows, csvRow("TOTAL", workspace))
    io.write(ctx, csv.encode(rows))
    return workspace
end

local function main(ctx: types.Context, argv: types.Paths): Report
    assert(#argv == 1, "Usage: fino SCRIPT DIRECTORY")
    local directory = argv[1]
    local files = {}
    for _, entry in fs.list(ctx, directory) do
        if entry.kind == "file" then
            table.insert(files, path.join(ctx, directory, entry.name))
        end
    end
    return printReport(ctx, files)
end

return {
    main = main, count = count, report = report, ["print-report"] = printReport, ["write-csv"] = writeCsv,
    tasks = {
        report = function(ctx: types.ReportContext, argv: types.Paths)
            assert(#argv > 0, "Usage: fino task SCRIPT report FILE [FILE ...]")
            return printReport(ctx, argv)
        end,
        glob = function(ctx: types.GlobReportContext, argv: types.Paths)
            assert(#argv == 2, "Usage: fino task SCRIPT glob DIRECTORY PATTERN")
            return printReport(ctx, fs.glob(ctx, argv[1], argv[2]))
        end,
        csv = function(ctx: types.CsvGlobContext, argv: types.Paths)
            assert(#argv == 2, "Usage: fino task SCRIPT csv DIRECTORY PATTERN")
            return writeCsv(ctx, fs.glob(ctx, argv[1], argv[2]))
        end,
    },
}
