--!strict
local fs = require("@lune/fs")
local process = require("@lune/process")
local workload = require("./workload")

local root, scratch, python, child = table.unpack(process.args)

local function join(base: string, name: string): string
    return base .. "/" .. name
end

local function list(directory: string): {workload.Entry}
    local entries = {}
    for _, name in fs.readDir(directory) do
        local target = join(directory, name)
        local kind = if fs.isDir(target) then "directory" elseif fs.isFile(target) then "file" else "other"
        table.insert(entries, {name = name, kind = kind})
    end
    return entries
end

local function matching(directory: string): {string}
    local paths = {}
    for _, entry in list(directory) do
        local target = join(directory, entry.name)
        if entry.kind == "directory" then
            for _, nested in matching(target) do
                table.insert(paths, nested)
            end
        elseif entry.kind == "file" and string.match(entry.name, "%.txt$") then
            table.insert(paths, target)
        end
    end
    return paths
end

workload.filesystem(root, join, fs.readFile, list, matching, function(file, bytes, directory, missing)
    local info = fs.metadata(file)
    local dir = fs.metadata(directory)
    local absent = fs.metadata(missing)
    assert(info.exists == true and info.kind == "file" and info.size == bytes)
    assert(dir.exists == true and dir.kind == "dir" and dir.size == nil)
    assert(absent.exists == false and absent.kind == nil and absent.size == nil)
end)
workload.mutation(join(scratch, "mutation"), fs.writeDir, join, fs.writeFile, fs.readFile, function(file)
    return fs.metadata(file).size
end, fs.removeFile, fs.removeDir)

workload.captured(process.exec(python, {child, "capture-keep", "two words", "--flag", ""}, {
    cwd = scratch,
    env = {FINO_COMPAT_OVERLAY = "overlay", FINO_COMPAT_EMPTY = ""},
}))

local inherited = process.exec(python, {child, "parent-env"})
assert(inherited.ok and inherited.stdout == "" and inherited.stderr == "")

local input = "static input\n"
local echo = process.exec(python, {child, "echo"}, {stdio = {stdin = input}})
assert(echo.ok and echo.stdout == input)
print("process stdin: one-shot input")

local job = process.create(python, {child, "interactive"})
workload.interactive(function(size)
    return job.stdout:read(size)
end, function(bytes)
    job.stdin:write(bytes)
end, function()
    job.stdin:close()
end, function()
    return job:status().ok
end)
