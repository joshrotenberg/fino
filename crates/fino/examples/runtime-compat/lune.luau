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

workload.filesystem(root, join, fs.readFile, list, matching)
workload.mutation(join(scratch, "mutation"), fs.writeDir, join, fs.writeFile, fs.readFile, function(file)
    return fs.metadata(file).size
end, fs.removeFile, fs.removeDir)

workload.captured(process.exec(python, {child, "capture", "two words", "--flag", ""}, {
    cwd = scratch,
    env = {FINO_COMPAT_OVERLAY = "overlay"},
}))

local input = "static input\n"
local echo = process.exec(python, {child, "echo"}, {stdio = {stdin = input}})
assert(echo.ok and echo.stdout == input)
print("process stdin: one-shot input")

local job = process.create(python, {child, "interactive"})
local ready = ""
while #ready < 6 do
    ready ..= assert(job.stdout:read(6 - #ready), "child exited before announcing readiness")
end
assert(ready == "ready\n", "child should announce before receiving input")
job.stdin:write("script reply\n")
job.stdin:close()
assert(job.stdout:readToEnd() == "script reply\n")
assert(job:status().ok)
print("process handle: read, write, close, wait")
