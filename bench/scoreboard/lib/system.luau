--!strict
-- What the harness asks the operating system, read from /proc or from a small
-- system command where Fino has no call for it.
local env = require("@fino/env")
local fs = require("@fino/fs")
local host = require("@fino/host")
local path = require("@fino/path")
local process = require("@fino/process")
local task = require("@fino/task")
local text = require("./text")

export type Context = host.Context

-- Raise the pending Ctrl-C, if there is one. Fino keeps the request until the
-- script ends and delivers it whenever a task waits; writing a file is not
-- such a moment.
local function check_interrupt(ctx: Context)
    task.scope(ctx, function(scope)
        scope.wait(0)
    end)
end

-- `pcall` for work whose failure is a result. `pcall` also catches Ctrl-C and
-- the deadline of the whole evaluation, which are none: they are raised again.
local function try<A..., R...>(ctx: Context, body: (A...) -> R..., ...: A...): (boolean, any)
    local ok, result = pcall(body :: any, ...)
    if not ok then
        check_interrupt(ctx)
    end
    return ok, result
end

-- Run a command that must succeed and return its standard output.
local function capture(ctx: Context, argv: {string}, input: string?): string
    local result = process.run(ctx, argv, {input = input, max_output = 16 * 1024 * 1024})
    if not result.success then
        error(`{argv[1]} failed: {text.trim(result.stderr or "")}`, 0)
    end
    return result.stdout or ""
end

-- The contents of a file that may not be there.
local function read_if_present(ctx: Context, file: string): string?
    local ok, contents = pcall(fs.read, ctx, file)
    return if ok then contents else nil
end

local function exists(ctx: Context, file: string): boolean
    return fs.metadata(ctx, file) ~= nil
end

local function is_directory(ctx: Context, file: string): boolean
    local found = fs.metadata(ctx, file)
    return found ~= nil and found.kind == "directory"
end

-- Remove a file, a link or a whole directory, if it is there.
local function remove(ctx: Context, file: string)
    local found = fs.metadata(ctx, file)
    if found == nil then
        return
    elseif found.kind == "directory" then
        fs.rmdir(ctx, file, {recursive = true})
    else
        fs.remove_file(ctx, file)
    end
end

local function absolute(ctx: Context, file: string): string
    if not text.starts_with(file, "/") then
        file = path.join(ctx, fs.read_link(ctx, "/proc/self/cwd"), file)
    end
    return path.normalize(ctx, file)
end

local function is_executable(ctx: Context, file: string): boolean
    return process.shell(ctx, '[ -f "$1" ] && [ -x "$1" ]', {file}).success
end

-- The path of a command, or nil when it is not installed.
local function which(ctx: Context, name: string): string?
    for directory in (env.get(ctx, "PATH") or ""):gmatch("[^:]+") do
        local candidate = path.join(ctx, directory, name)
        if exists(ctx, candidate) and is_executable(ctx, candidate) then
            return candidate
        end
    end
    return nil
end

local function process_id(ctx: Context): number
    return assert(tonumber(fs.read_link(ctx, "/proc/self")), "/proc/self is not a process id")
end

-- The Fino that runs this script.
local function own_binary(ctx: Context): string
    return fs.read_link(ctx, "/proc/self/exe")
end

-- `@fino/hash` takes at most 16 MiB held in memory, and the binaries and the
-- 100 MiB file are larger.
local function sha256_file(ctx: Context, file: string): string
    return assert(capture(ctx, {"sha256sum", "--", file}):match("%x+"), "sha256sum printed no digest")
end

local function load_averages(ctx: Context): {number}
    local result: {number} = {}
    for value in fs.read(ctx, "/proc/loadavg"):gmatch("%d+%.%d+") do
        table.insert(result, assert(tonumber(value)))
    end
    return result
end

local settings: {[string]: number} = {}

local function setting(ctx: Context, name: string): number
    local value = settings[name] or tonumber(text.trim(capture(ctx, {"getconf", name})))
    settings[name] = assert(value, `getconf {name} printed no number`)
    return settings[name]
end

local function cores(ctx: Context): number
    return setting(ctx, "_NPROCESSORS_ONLN")
end

-- CPU seconds the whole machine has spent not idle, or nil where /proc/stat
-- is not available.
local function machine_cpu_seconds(ctx: Context): number?
    local line = (read_if_present(ctx, "/proc/stat") or ""):match("^cpu +([^\n]*)")
    local fields: {number} = {}
    for value in (line or ""):gmatch("%d+") do
        table.insert(fields, assert(tonumber(value)))
    end
    if #fields < 8 then
        return nil
    end
    local busy = 0
    for index = 1, 8 do
        if index ~= 4 and index ~= 5 then -- idle and iowait
            busy += fields[index]
        end
    end
    return busy / setting(ctx, "CLK_TCK")
end

-- CPU seconds of the child processes this process has waited for: `cutime`
-- and `cstime`. The command name before them can hold spaces and brackets.
local function children_cpu_seconds(ctx: Context): number
    local after_name = fs.read(ctx, "/proc/self/stat"):match("^.*%) (.*)$") or ""
    local fields = after_name:split(" ")
    return (assert(tonumber(fields[14])) + assert(tonumber(fields[15]))) / setting(ctx, "CLK_TCK")
end

local function open_file_limits(ctx: Context): (number, number)
    local soft, hard = fs.read(ctx, "/proc/self/limits"):match("Max open files%s+(%S+)%s+(%S+)")
    return tonumber(soft) or math.huge, tonumber(hard) or math.huge
end

-- Raise this process's soft limit of open files, which its children inherit,
-- to the hard limit or 65,536. Without `prlimit` the limit stays, and the
-- HTTP rows check what it is.
local function raise_open_file_limit(ctx: Context)
    local _, hard = open_file_limits(ctx)
    process.shell(ctx, 'prlimit --pid "$1" --nofile="$2"', {tostring(process_id(ctx)), `{math.min(hard, 65536)}:`})
end

return {
    check_interrupt = check_interrupt, try = try, capture = capture, read_if_present = read_if_present, exists = exists, is_directory = is_directory,
    remove = remove, absolute = absolute, is_executable = is_executable, which = which, process_id = process_id,
    own_binary = own_binary,
    sha256_file = sha256_file, load_averages = load_averages, cores = cores,
    machine_cpu_seconds = machine_cpu_seconds, children_cpu_seconds = children_cpu_seconds,
    open_file_limits = open_file_limits, raise_open_file_limit = raise_open_file_limit,
}
