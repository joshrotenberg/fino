--!strict
-- fino: script
local host = require("@fino/host")
local fs = require("@fino/fs")
local path = require("@fino/path")
local process = require("@fino/process")
local task = require("@fino/task")
local workload = require("./workload")

local ctx, args = host.arguments(...)
local root, scratch, python, child = table.unpack(args)

workload.filesystem(root, function(base, name)
    return path.join(ctx, base, name)
end, ctx.fs.read, function(directory)
    local entries: {workload.Entry} = {}
    for _, entry in fs.list(ctx, directory) do
        table.insert(entries, {name = entry.name, kind = entry.kind})
    end
    return entries
end, function(directory)
    return fs.glob(ctx, directory, "**/*.txt")
end, function(file, bytes, directory, missing)
    local info = assert(fs.metadata(ctx, file))
    assert(info.kind == "file" and info.size == bytes)
    local dir = assert(fs.metadata(ctx, directory))
    assert(dir.kind == "directory" and dir.size == nil)
    assert(fs.metadata(ctx, missing) == nil)
end)

local binary = path.join(ctx, root, "binary.bin")
local expected = string.char(0, 255, 10)
assert(fs.read_bounded(ctx, binary, #expected) == expected)
local readOk, err = pcall(fs.read_bounded, ctx, binary, #expected - 1)
assert(not readOk and string.find(tostring(err), "input exceeds 2 bytes", 1, true))
assert(fs.read_bounded(ctx, binary, #expected) == expected)
print("filesystem bounded read: exact limit, overflow, recovery")

local result = process.run(ctx, {python, child, "capture-unset", "two words", "--flag", ""}, {
    cwd = scratch,
    env = {FINO_COMPAT_OVERLAY = "overlay", FINO_COMPAT_EMPTY = "", FINO_COMPAT_DROP = false},
})
workload.captured({
    ok = result.success,
    code = result.status,
    stdout = assert(result.stdout),
    stderr = assert(result.stderr),
})

local inherited = process.run(ctx, {python, child, "parent-env"})
assert(inherited.success and inherited.stdout == "" and inherited.stderr == "")

local input = "static input\n"
local echo = process.run(ctx, {python, child, "echo"}, {input = input})
assert(echo.success and echo.stdout == input and echo["stdin-complete"])
print("process stdin: one-shot input")

local ok, failure = pcall(function()
    process.run(ctx, {python, child, "wait"}, {["timeout-ms"] = 100})
end)
assert(not ok and string.find(tostring(failure), "ctx.process.run: timeout:", 1, true))
print("process deadline: Fino timeout reported")

assert(task.scope(ctx, function(scope)
    local job = process.spawn(ctx, scope, {python, child, "interactive"})
    workload.interactive(job.read_stdout, job.write, job.close_stdin, function()
        return job.wait().success
    end)
end) == "completed")

local missing = path.join(ctx, scratch, "absent-executable")
assert(not pcall(function()
    process.run(ctx, {missing})
end), "missing executable should raise")
print("process launch: missing executable raised")

if args[5] == "signal" then
    local terminated = process.run(ctx, {python, child, "signal"})
    assert(terminated.success == false and terminated.status == 143 and terminated.signal == 15)
    assert(terminated.stdout == "" and terminated.stderr == "")
    print("process signal: SIGTERM")
end
