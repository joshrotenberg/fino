-- Exercise actual emitted Lua through standard libraries and explicit modules.
local native_open, native_stdout = io.open, io.stdout
local forbidden = function() error('OPTIONAL_DEPENDENCY_EVALUATED', 0) end
for _, name in ipairs({'Test.Builder', 'project_tasks', 'testing.test_tools', 'automation.prepare', 'fino.json'}) do
    package.preload[name] = forbidden
end
-- Fino's ordinary source loader owns module reads through io.open.
io.open = function(path, ...)
    if type(path) == 'string' and (path:match('%.lua$') or path:match('%.fnl$')) then
        return native_open(path, ...)
    end
    return forbidden()
end
local tool = require('textstats')
assert(rawequal(tool, require('textstats')) and package.loaded['report.summary'] == nil)
for _, args in ipairs({table.pack(), table.pack(nil), table.pack(false), table.pack(''),
                       table.pack('bad\0path'), table.pack('\255'), table.pack('file', nil)}) do
    assert(not pcall(tool.read, table.unpack(args, 1, args.n)))
end
io.open = native_open
local summary = require('report.summary')
local original_count, original_read = summary.count, summary.read
local retained
summary.count = function(...)
    retained = original_count(...)
    return retained
end
local values = table.pack(tool.count('\0a\255\n', 'literal ; ? café'))
assert(values.n == 1 and rawequal(values[1], retained))
local row = values[1]
assert(row.bytes == 4 and row.lines == 1 and row.words == 1)
local describe = row.describe
row.file, row.words = 'edited', 7
assert(rawequal(row.describe, describe) and describe() == 'edited: 4 bytes, 1 lines, 7 words.')
row.words = false
assert(not pcall(describe))
summary.count = original_count
local binary = tool.read('binary ; ? café')
assert(binary.bytes == 4 and binary.lines == 1 and binary.words == 1)
local writes, flushes = {}, 0
summary.read = function(filename)
    retained = original_read(filename)
    return retained
end
io.stdout = {write=function(self, text) writes[#writes+1]=text;return self end,
             flush=function() flushes=flushes+1;return true end}
values = table.pack(tool.run('notes.txt'))
io.stdout = native_stdout
assert(values.n == 1 and rawequal(values[1], retained))
assert(#writes == 1 and flushes == 1 and writes[1] == 'notes.txt: 8 bytes, 1 lines, 2 words.\n')
summary.read = original_read
local marker = setmetatable({}, {__tostring=function() error('COERCED', 0) end})
for _, boxed in ipairs({table.pack(marker), table.pack('unexpected string'), table.pack(false), table.pack(nil)}) do
    local expected = boxed[1]
    local _, native_error = pcall(error, expected, 0)
    summary.read = function() error(expected, 0) end
    local ok, err = pcall(tool.read, 'notes.txt')
    assert(not ok and rawequal(err, native_error))
end
summary.read = original_read
for _, phase in ipairs({'write', 'flush'}) do
    io.stdout = {write=function(self)
        if phase == 'write' then return nil, marker end
        return self
    end, flush=function() error(marker, 0) end}
    local ok, err = pcall(tool.run, 'notes.txt')
    io.stdout = native_stdout
    assert(not ok and rawequal(err, marker))
end
for _, name in ipairs({'Test.Builder', 'project_tasks', 'testing.test_tools', 'automation.prepare', 'fino.json'}) do
    assert(package.loaded[name] == nil)
end
if not _G.repl then assert(package.loaded.fennel == nil) end
print('STARTER_DELIVERY_OK '.._VERSION)
