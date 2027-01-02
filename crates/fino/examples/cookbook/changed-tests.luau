--!strict
-- fino: script
-- Print the tests to run for the files changed against a base branch, one path per line.
-- login.py belongs to test_login.py, login_test.py, login.test.py, login_spec.py or loginTest.py in
-- any directory. Uncommitted changes count. New files count after `git add`.
-- Exits with 1 when Git fails, such as for a BASE that does not exist.
-- Usage: fino changed-tests.luau [BASE]
-- Replaces: `git diff --name-only main... | grep '^tests/' | xargs pytest` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local function git_paths(...: string): {string}
    -- 16 MiB is the most that Fino captures. The default of 1 MiB is too small for a large repository.
    local result = process.run(ctx, {"git", ...}, {max_output = 16 * 1024 * 1024})
    if not result.success then
        process.exit(ctx, 1, `git {(...)} failed: {string.match(result.stderr or "", "[^\n]*")}`)
    end
    -- With -z a NUL ends each path, and Git does not quote unusual names.
    local paths = string.split(result.stdout or "", "\0")
    table.remove(paths)
    return paths
end

local function stem(file: string): string
    return (string.gsub(path.basename(ctx, file) or "", "(.)%.[^.]*$", "%1"))
end

local function subject_of(file: string): string?
    for _, pattern in {"^test_(.+)$", "^(.+)[_.]test$", "^(.+)[_.]spec$", "^(.+)Test$"} do
        local subject = string.match(stem(file), pattern)
        if subject then
            return subject
        end
    end
    return nil
end

git_paths("rev-parse", "--git-dir") -- Outside a repository, `git diff` complains about its options.
local changed = git_paths("diff", "--name-only", "--relative", "--merge-base", "-z", argv[1] or "main", "--")
local wanted: {[string]: boolean} = {}
for _, file in changed do
    -- A changed test selects itself, and also the other tests of the same file.
    wanted[subject_of(file) or stem(file)] = true
end

local tested: {[string]: boolean} = {}
-- Git lists the paths in order, so the output needs no sort.
for _, file in git_paths("ls-files", "-z") do
    local subject = subject_of(file)
    if subject and wanted[subject] then
        tested[subject] = true
        io.write_line(ctx, file)
    end
end
for _, file in changed do
    if not tested[subject_of(file) or stem(file)] then
        io.write_error_line(ctx, `no test for {file}`)
    end
end
