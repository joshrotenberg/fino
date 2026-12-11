-- Place the pinned Lute 1.0.0 batteries/cli.luau next to this file as lute-cli.luau.
local cli = require("./lute-cli")
local raw = require("@std/process").args
local file = raw[2] == "file-summary"
local parser = cli.parser()
parser:add("help", "flag", {aliases = {"h"}})
if file then
    parser:add("directory", "positional", {})
    parser:add("recursive", "flag", {aliases = {"r"}})
    parser:add("format", "option", {default = "text"})
else
    assert(raw[2] == "journal" and raw[3] == "replay", "expected journal replay")
    parser:add("database", "positional", {})
    parser:add("limit", "option", {default = "10"})
end
local args = {table.unpack(raw, if file then 3 else 4)}
parser:parse(args)
if parser:has("help") then
    print(parser:usage(if file then "file-summary" else "journal replay"))
    parser:help()
elseif file then
    local format = parser:get("format")
    assert(format == "text" or format == "csv", "--format expects text or csv")
    print(string.format("%s %s %s", assert(parser:get("directory")), tostring(parser:has("recursive")), format))
else
    local token = assert(parser:get("limit"))
    local n = token:match("^%d+$") and tonumber(token)
    assert(n and n >= 1 and n <= 2^53 - 1, "--limit expects a positive integer")
    print(string.format("%s %d", assert(parser:get("database")), n))
end
