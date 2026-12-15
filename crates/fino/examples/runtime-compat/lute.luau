--!strict
local rawFs = require("@lute/fs")
local fs = require("@std/fs")
local path = require("@std/path")
local process = require("@std/process")
local workload = require("./workload")

local _, root, scratch, python, child = table.unpack(process.args)

local function join(base: string, name: string): string
    return path.format(path.join(base, name))
end

workload.filesystem(root, join, fs.readFileToString, function(directory)
    local entries = {}
    for _, entry in fs.listDirectory(directory) do
        local kind = if entry.type == "dir" then "directory" elseif entry.type == "file" then "file" else "other"
        table.insert(entries, {name = entry.name, kind = kind})
    end
    return entries
end, function(directory)
    local paths = {}
    -- The pinned runtime's iterator yields, so call it outside the for-loop boundary.
    local nextPath = fs.walk(directory, {recursive = true})
    while true do
        local entry = nextPath()
        if not entry then
            break
        end
        local target = path.format(entry)
        if string.match(target, "%.txt$") and fs.type(entry) == "file" then
            table.insert(paths, target)
        end
    end
    return paths
end, function(file, bytes, directory, missing)
    local info = fs.metadata(file)
    assert(info.type == "file" and info.size == bytes)
    local dir = fs.metadata(directory)
    assert(dir.type == "dir" and type(dir.size) == "number")
    assert(not pcall(fs.metadata, missing))
end)

workload.mutation(join(scratch, "mutation"), function(directory)
    fs.createDirectory(directory)
end, join, fs.writeStringToFile, fs.readFileToString, function(file)
    local metadata = fs.metadata(file)
    assert(metadata.size == rawFs.stat(file).size)
    return metadata.size
end, fs.remove, function(directory)
    fs.removeDirectory(directory)
end)

local result = process.run({python, child, "capture-keep", "two words", "--flag", ""}, {
    cwd = scratch,
    env = {FINO_COMPAT_OVERLAY = "overlay", FINO_COMPAT_EMPTY = ""},
})
workload.captured({
    ok = result.ok,
    code = result.exitcode,
    stdout = result.stdout,
    stderr = result.stderr,
})

local inherited = process.run({python, child, "parent-env"})
assert(inherited.ok and inherited.stdout == "" and inherited.stderr == "")

local missing = join(scratch, "absent-executable")
assert(not pcall(function()
    process.run({missing})
end), "missing executable should raise")
print("process launch: missing executable raised")

if process.args[6] == "signal" then
    local terminated = process.run({python, child, "signal"})
    assert(terminated.ok == false and terminated.exitcode == 0)
    print("process signal: SIGTERM")
end
