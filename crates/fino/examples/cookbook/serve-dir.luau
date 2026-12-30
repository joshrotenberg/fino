--!strict
-- fino: script
-- Serve a directory over HTTP on this machine, with an index of its files.
-- Usage: fino serve-dir.luau [DIRECTORY] [PORT]
-- Replaces: `python3 -m http.server --bind 127.0.0.1 8000` (Python)
local fs = require("@fino/fs")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local path = require("@fino/path")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local root = argv[1] or "."
local port = tonumber(argv[2] or "0") or error("PORT must be a number")
local TYPES = {css = "text/css", html = "text/html", js = "text/javascript", json = "application/json",
    md = "text/markdown", png = "image/png", svg = "image/svg+xml", txt = "text/plain"}

local function reply(target: string): (number, string, string)
    local name = string.gsub(string.gsub(target, "%?.*$", ""), "%%(%x%x)", function(code)
        return string.char(tonumber(code, 16) :: number)
    end)
    for _, part in string.split(name, "/") do
        if part == ".." or string.find(part, "\\", 1, true) then
            return 403, "text/plain", "forbidden\n"
        end
    end
    local file = path.join(ctx, root, "." .. name)
    local metadata = fs.metadata(ctx, file)
    if metadata ~= nil and metadata.kind == "file" then
        local extension = string.match(file, "%.(%w+)$") or ""
        return 200, TYPES[extension] or "application/octet-stream", fs.read(ctx, file)
    elseif metadata ~= nil and metadata.kind == "directory" then
        local lines: {string} = {}
        for _, entry in fs.list(ctx, file) do
            table.insert(lines, entry.name .. if entry.kind == "directory" then "/\n" else "\n")
        end
        return 200, "text/plain", table.concat(lines)
    end
    return 404, "text/plain", "not found\n"
end

assert(fs.list(ctx, root))
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope, port)
    io.write_line(ctx, `serving {root} at {server.url}/`)
    while true do
        local exchange = server.accept()
        scope.spawn(function()
            local status, kind, body = reply(exchange.target)
            local writer = exchange.respond(status, {{name = "content-type", value = kind}})
            writer.write(body)
            writer.close()
        end)
    end
end)
