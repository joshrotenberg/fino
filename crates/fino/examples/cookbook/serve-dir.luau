--!strict
-- fino: script
-- Serve a directory over HTTP on this machine, with an index of its files.
-- Symbolic links inside the directory are listed but answer 404, so no request leads outside it.
-- Exits with 1 when DIRECTORY is missing or is a file, and 2 for wrong usage.
-- Usage: fino serve-dir.luau [DIRECTORY] [PORT]
-- Replaces: `python3 -m http.server --bind 127.0.0.1 8000` (Python)
local fs = require("@fino/fs")
local host = require("@fino/host")
local http = require("@fino/http")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)
local root = argv[1] or "."
local port = tonumber(argv[2] or "0") or -1
if not (port >= 0 and port <= 65535 and port % 1 == 0) then process.exit(ctx, 2, "PORT must be a whole number from 0 to 65535") end
local TYPES = {css = "text/css", html = "text/html", js = "text/javascript", json = "application/json",
    md = "text/markdown", png = "image/png", svg = "image/svg+xml", txt = "text/plain"}

local function reply(target: string): (number, string, string)
    local name = string.gsub(string.gsub(target, "%?.*$", ""), "%%(%x%x)", function(code)
        return string.char(tonumber(code, 16) :: number)
    end)
    -- A target without a slash in front, such as `GET .`, would name a parent directory.
    if string.sub(name, 1, 1) ~= "/" or string.find(name .. "/", "/../", 1, true) or string.find(name, "\\", 1, true) then
        return 403, "text/plain", "forbidden\n"
    end
    local file, kind = root, "directory"
    for part in string.gmatch(name, "[^/]+") do
        -- metadata describes a link itself, so a link on the way ends the walk here.
        local metadata = if kind == "directory" then fs.metadata(ctx, `{file}/{part}`) else nil
        if metadata == nil then return 404, "text/plain", "not found\n" end
        file, kind = `{file}/{part}`, metadata.kind
    end
    if kind == "file" then
        local extension = string.match(file, "%.(%w+)$") or ""
        return 200, TYPES[extension] or "application/octet-stream", fs.read(ctx, file)
    elseif kind == "directory" then
        local lines: {string} = {}
        for _, entry in fs.list(ctx, file) do
            table.insert(lines, entry.name .. if entry.kind == "directory" then "/\n" else "\n")
        end
        return 200, "text/plain", table.concat(lines)
    end
    return 404, "text/plain", "not found\n"
end

local function answer(exchange: http.Exchange)
    local ok, status, kind, body = pcall(reply, exchange.target)
    if not ok then
        io.write_error_line(ctx, `{exchange.target}: {status}`)
        status, kind, body = 500, "text/plain", "cannot read this path\n"
    end
    local writer = exchange.respond(status, {{name = "content-type", value = kind}})
    writer.write(body)
    writer.close()
end
local there, info = pcall(fs.metadata, ctx, root .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 1, `cannot list {root}`) end
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope, port)
    io.write_line(ctx, `serving {root} at {server.url}/`)
    while true do
        local exchange = server.accept()
        -- An error that leaves a task ends the server, and respond raises when the client has gone.
        scope.spawn(function() pcall(answer, exchange) end)
    end
end)
