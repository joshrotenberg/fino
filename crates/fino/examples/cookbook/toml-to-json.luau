--!strict
-- fino: script
-- Convert a TOML file to JSON. Dates become text.
-- Usage: fino toml-to-json.luau FILE
-- Replaces: `python3 -c 'import json,sys,tomllib; print(json.dumps(tomllib.load(sys.stdin.buffer)))' < Cargo.toml` (Python)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local process = require("@fino/process")
local toml = require("@fino/toml")
local ctx, argv = host.arguments(...)

if #argv ~= 1 then process.exit(ctx, 2, "usage: toml-to-json.luau FILE") end
local file = argv[1]
local ok, document = pcall(toml.decode, fs.read(ctx, file))
if not ok then
    local line, column, problem = string.match(tostring(document), "line (%d+), column (%d+): ([^\n]+)")
    error(if line then `{file}:{line}:{column}: {problem}` else `{file}: {document}`, 0)
end

local encoded, text = pcall(json.encode, document)
if not encoded then
    error(`{file}: {string.match(tostring(text), "[^\n]+")}`, 0)
end
io.write_line(ctx, text)
