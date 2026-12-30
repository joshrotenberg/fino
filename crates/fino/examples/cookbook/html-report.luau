--!strict
-- fino: script
-- Turn the JSON report of Vitest or Jest into one HTML page.
-- Usage: fino html-report.luau RESULTS.json > report.html
-- Replaces: a script with `json.load`, `html.escape` and an f-string template (Python)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local ctx, argv = host.arguments(...)

type Test = {fullName: string, status: string, duration: number?, failureMessages: {string}?}
type Report = {
    numTotalTests: number,
    numFailedTests: number,
    testResults: {{name: string, assertionResults: {Test}}},
}

local file = argv[1] or error("usage: html-report.luau RESULTS.json")
local report = json.decode(fs.read(ctx, file)) :: Report
if type(report) ~= "table" or type(report.testResults) ~= "table" then
    error(`{file} is not a Vitest or Jest report: it has no "testResults"`)
end

local ENTITIES = {["&"] = "&amp;", ["<"] = "&lt;", [">"] = "&gt;", ['"'] = "&quot;"}
local function escape(text: string): string
    return (string.gsub(text, '[&<>"]', ENTITIES))
end

io.write(ctx, [[
<!DOCTYPE html>
<html lang="en">
<meta charset="utf-8">
<title>Test report</title>
<style>
body { font-family: sans-serif; margin: 2em }
td { padding: 0.2em 1em; vertical-align: top }
.failed { background: #fdd }
</style>
]])
io.write_line(ctx, `<h1>{report.numFailedTests} of {report.numTotalTests} tests failed</h1>`)
for _, suite in report.testResults do
    io.write_line(ctx, `<h2>{escape(suite.name)}</h2>\n<table>`)
    for _, test in suite.assertionResults do
        local name = escape(test.fullName)
        for _, message in test.failureMessages or {} do
            name ..= `<pre>{escape(message)}</pre>`
        end
        -- A skipped test has no duration.
        local duration = if type(test.duration) == "number" then string.format("%.0f ms", test.duration) else ""
        local status = escape(test.status)
        io.write_line(ctx, `<tr class="{status}"><td>{status}</td><td>{name}</td><td>{duration}</td></tr>`)
    end
    io.write_line(ctx, "</table>")
end
io.write_line(ctx, "</html>")
