--!strict
-- fino: script
-- Turn an image into a data: URI for CSS or HTML. The image can have up to 3 MiB.
-- Exits with 1 when IMAGE cannot be read or is over 3 MiB, and 2 for wrong usage.
-- Usage: fino data-uri.luau IMAGE
-- Replaces: `echo "data:image/png;base64,$(base64 -w0 logo.png)"` (shell)
local base64 = require("@fino/base64")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local TYPES: {[string]: string} = {
    avif = "image/avif",
    gif = "image/gif",
    ico = "image/x-icon",
    jpeg = "image/jpeg",
    jpg = "image/jpeg",
    png = "image/png",
    svg = "image/svg+xml",
    webp = "image/webp",
}

local file = argv[1] or process.exit(ctx, 2, "usage: data-uri.luau IMAGE")
local extension = string.lower(string.match(file, "%.(%w+)$") or "")
local mediaType = TYPES[extension] or process.exit(ctx, 2, `{file} has no known image extension, such as .png or .svg`)
local read, image = pcall(fs.read, ctx, file)
if not read then process.exit(ctx, 1, `cannot read {file}`) end
if #image > 3 * 1024 * 1024 then process.exit(ctx, 1, `{file} is over 3 MiB`) end
io.write_line(ctx, `data:{mediaType};base64,{base64.encode(image)}`)
