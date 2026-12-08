--!strict
local fs = require("@fino/fs-types")
local path = require("@fino/path-types")
local io = require("@fino/io-types")

export type ReportContext = fs.Context & io.OutputContext
export type GlobReportContext = ReportContext & fs.GlobContext
export type CsvReportContext = fs.Context & io.WriteContext
export type CsvGlobContext = CsvReportContext & fs.GlobContext
export type Context = path.Context & ReportContext & {fs: {
    read: (string) -> string,
    list: (string) -> fs.Entries,
}}
export type Row = {file: string, bytes: number, lines: number, words: number}
export type Rows = {Row}
export type Paths = {string}
return {}
