--!strict
-- fino: script
-- Check that the tools a project needs are installed and new enough, and list all of them.
-- It takes the first number that NAME --version or NAME version prints.
-- Exits with 1 when a tool is missing or too old, and 2 for wrong usage.
-- Usage: fino tool-versions.luau NAME[=MINIMUM] ...
-- Replaces: `command -v jq || exit 1; printf '%s\n' 2.30 "$v" | sort -VC` for each tool (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv == 0 then process.exit(ctx, 2, "usage: tool-versions.luau NAME[=MINIMUM] ...") end

local function installed_version(name: string): string?
    for _, argument in {"--version", "version"} do
        -- A tool that is not installed raises. A tool that waits for input or hangs hits the limit.
        local ok, result = pcall(function()
            return process.run(ctx, {name, argument}, {timeout_ms = 10000})
        end)
        if not ok then
            return nil
        end
        -- Some tools, such as older Java, print the version to standard error.
        local text = (result.stdout or "") .. (result.stderr or "")
        local version = string.match(text, "%d+%.[%d.]*%d") or string.match(text, "%d+")
        if result.success and version then
            return version
        end
    end
    return "unknown"
end

local function at_least(version: string, minimum: string): boolean
    local have, need = string.split(version, "."), string.split(minimum, ".")
    for index, part in need do
        local a, b = tonumber(have[index]) or 0, tonumber(part) or 0
        if a ~= b then
            return a > b
        end
    end
    return true
end

local failed = 0
for _, argument in argv do
    local name, minimum = string.match(argument, "^([^=]+)=(%d[%d.]*)$")
    if (name == nil and string.find(argument, "=", 1, true)) or string.find(minimum or "", "%.%.") then
        process.exit(ctx, 2, `"{argument}" is not NAME=MINIMUM, such as git=2.30`)
    end
    local tool = name or argument
    local version = installed_version(tool)
    local good = version ~= nil and (minimum == nil or (version ~= "unknown" and at_least(version, minimum)))
    failed += if good then 0 else 1
    local needs = if minimum then ` (needs {minimum})` else ""
    io.write_line(ctx, `{if good then "ok  " else "FAIL"} {tool} {version or "not found"}{needs}`)
end
if failed > 0 then
    process.exit(ctx, 1, `{failed} of {#argv} tools are missing or too old`)
end
