--!strict
local types = require("@fino/fs-types")
local walking = require("@fino/fs-walk")
local watching = require("@fino/fs-watch")
local task = require("@fino/task-types")
local check = require("@fino/context-check").check

export type MkdirOptions = types.MkdirOptions
export type RmdirOptions = types.RmdirOptions
export type CopyFileOptions = types.CopyFileOptions
export type CopyDirOptions = types.CopyDirOptions
export type MoveFileOptions = types.MoveFileOptions
export type SymlinkKind = types.SymlinkKind

local function readBounded(ctx: types.BoundedReadContext, path: string, maxBytes: number): string
    check(ctx, "fs", "fs.read_bounded")
    return ctx.fs.read_bounded(path, maxBytes)
end

local function write(ctx: types.WriteContext, path: string, contents: string)
    check(ctx, "fs", "fs.write")
    ctx.fs.write(path, contents)
end

local function writeNew(ctx: types.WriteNewContext, path: string, contents: string, mode: number)
    check(ctx, "fs", "fs.write_new")
    local create = ctx.fs.write_new
    if type(create) ~= "function" then
        error("fs.write_new: host does not provide fs.write_new", 2)
    end
    create(path, contents, mode)
end

local function removeFile(ctx: types.RemoveFileContext, path: string)
    check(ctx, "fs", "fs.remove_file")
    ctx.fs.remove_file(path)
end

local function copyFile(ctx: types.CopyFileContext, source: string, destination: string, options: CopyFileOptions?)
    check(ctx, "fs", "fs.copy_file")
    ctx.fs.copy_file(source, destination, options)
end

local function copyDir(ctx: types.CopyDirContext, source: string, destination: string, options: CopyDirOptions?)
    check(ctx, "fs", "fs.copy_dir")
    ctx.fs.copy_dir(source, destination, options)
end

local function moveFile(ctx: types.MoveFileContext, source: string, destination: string, options: MoveFileOptions?)
    check(ctx, "fs", "fs.move_file")
    ctx.fs.move_file(source, destination, options)
end

local function symlink(ctx: types.SymlinkContext, target: string, link: string, targetKind: SymlinkKind?)
    check(ctx, "fs", "fs.symlink")
    ctx.fs.symlink(target, link, targetKind)
end

local function readLink(ctx: types.ReadLinkContext, path: string): string
    check(ctx, "fs", "fs.read_link")
    return ctx.fs.read_link(path)
end

local function hardLink(ctx: types.HardLinkContext, source: string, link: string)
    check(ctx, "fs", "fs.hard_link")
    ctx.fs.hard_link(source, link)
end

local function mkdir(ctx: types.MkdirContext, path: string, options: MkdirOptions?)
    check(ctx, "fs", "fs.mkdir")
    ctx.fs.mkdir(path, options)
end

local function rmdir(ctx: types.RmdirContext, path: string, options: RmdirOptions?)
    check(ctx, "fs", "fs.rmdir")
    ctx.fs.rmdir(path, options)
end

local function metadata(ctx: types.MetadataContext, path: string): types.Metadata?
    check(ctx, "fs", "fs.metadata")
    return ctx.fs.metadata(path)
end

local function read(ctx: types.Context, path: string): string
    check(ctx, "fs", "fs.read")
    return ctx.fs.read(path)
end

local function readLines(ctx: types.Context, path: string): types.Lines
    check(ctx, "fs", "fs.read_lines")
    local lines = string.split(ctx.fs.read(path), "\n")
    for index = 1, #lines - 1 do
        local line = lines[index]
        if line:sub(-1) == "\r" then
            lines[index] = line:sub(1, -2)
        end
    end
    if lines[#lines] == "" then
        table.remove(lines)
    end
    return lines
end

local function list(ctx: types.ListingContext, path: string): {types.Entry}
    check(ctx, "fs", "fs.list")
    local ordered: types.Entries = table.clone(ctx.fs.list(path))
    -- Fino's own provider sorts. A provider from a host may not.
    local previous = ""
    for _, entry in ordered do
        if entry.name < previous then
            table.sort(ordered, function(a: types.Entry, b: types.Entry) return a.name < b.name end)
            break
        end
        previous = entry.name
    end
    return ordered
end

local function walk(ctx: walking.Context, directory: string, maxDepth: walking.Depth)
    check(ctx, "fs", "fs.walk")
    check(ctx, "path", "fs.walk")
    return walking.walk(ctx, list, directory, maxDepth)
end

local function tempDir(ctx: types.TempDirContext, scope: task.Scope, parent: types.TempParent)
    check(ctx, "fs", "fs.temp_dir")
    return ctx.fs.temp_dir(scope.resource_owner(), parent)
end

local function tempFile(ctx: types.TempFileContext, scope: task.Scope, parent: types.TempParent)
    check(ctx, "fs", "fs.temp_file")
    return ctx.fs.temp_file(scope.resource_owner(), parent)
end

local function glob(ctx: types.GlobContext, directory: string, pattern: string): {string}
    check(ctx, "fs", "fs.glob")
    local ordered = table.clone(ctx.fs.glob(directory, pattern))
    table.sort(ordered)
    return ordered
end

return {
    read = read, read_bounded = readBounded, read_lines = readLines, write = write, write_new = writeNew, remove_file = removeFile, copy_file = copyFile, move_file = moveFile,
    symlink = symlink, read_link = readLink, hard_link = hardLink,
    mkdir = mkdir, rmdir = rmdir, copy_dir = copyDir, metadata = metadata, list = list, walk = walk,
    temp_dir = tempDir, temp_file = tempFile, glob = glob, watch = watching.watch,
}
