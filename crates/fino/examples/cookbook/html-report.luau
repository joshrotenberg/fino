--!strict
-- fino: script
-- Turn the JSON report of Vitest or Jest into one HTML page.
-- Exits with 1 when the file cannot be read or is not a report, and 2 for wrong usage.
-- Usage: fino html-report.luau RESULTS.json > report.html
-- Replaces: a script with `json.load`, `html.escape` and an f-string template (Python)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)
type Test = {fullName: string, status: string, duration: number?, failureMessages: {string}?}
type Suite = {name: string, status: string?, message: string?, assertionResults: {Test}}
type Report = {numTotalTests: number, numFailedTests: number, testResults: {Suite}}

local file = argv[1] or process.exit(ctx, 2, "usage: html-report.luau RESULTS.json")
local read, text = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
local parsed, decoded = pcall(json.decode, text)
if not parsed then process.exit(ctx, 1, `{file}: {string.match(tostring(decoded), "[^\n]+")}`) end
local report = decoded :: Report
if type(report) ~= "table" or type(report.testResults) ~= "table"
    or type(report.numTotalTests) ~= "number" or type(report.numFailedTests) ~= "number" then
    process.exit(ctx, 1, `{file} is not a Vitest or Jest report: numTotalTests, numFailedTests or testResults is wrong`)
end

local ENTITIES = {["&"] = "&amp;", ["<"] = "&lt;", [">"] = "&gt;", ['"'] = "&quot;"}
local function escape(text: string): string
    return (string.gsub(text, '[&<>"]', ENTITIES))
end

local body: {string}, broken = {}, 0
for _, suite in report.testResults do
    table.insert(body, `<h2>{escape(suite.name)}</h2>\n<table>`)
    local failed = false
    for _, test in if type(suite.assertionResults) == "table" then suite.assertionResults else {} do
        failed = failed or test.status == "failed"
        local name, status = escape(test.fullName), escape(test.status)
        for _, message in if type(test.failureMessages) == "table" then test.failureMessages else {} do
            name ..= `<pre>{escape(message)}</pre>`
        end
        -- A skipped test has no duration.
        local duration = if type(test.duration) == "number" then string.format("%.0f ms", test.duration) else ""
        table.insert(body, `<tr class="{status}"><td>{status}</td><td>{name}</td><td>{duration}</td></tr>`)
    end
    table.insert(body, "</table>")
    if suite.status == "failed" and not failed then
        broken += 1 -- a syntax error, for example, is only in the message of the file
        table.insert(body, `<pre class="failed">{escape(if type(suite.message) == "string" then suite.message else "no message")}</pre>`)
    end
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
local extra = if broken > 0 then `, and {broken} test files failed outside a test` else ""
io.write_line(ctx, `<h1>{report.numFailedTests} of {report.numTotalTests} tests failed{extra}</h1>`)
io.write_line(ctx, table.concat(body, "\n") .. "\n</html>")
