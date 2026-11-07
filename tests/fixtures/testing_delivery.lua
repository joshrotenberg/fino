-- Portable caller corpus over the real compiled modules and qualified engine.
local tools = require('testing.test_tools')
local suite = require('testing.summary_tests')
local tasks = require('testing.tasks')
local summary = require('report.summary')
assert(package.loaded['Test.Builder'] == nil)
for _, args in ipairs({table.pack(nil), table.pack(false), table.pack('--help')}) do
    local ok, err = pcall(tasks.test, table.unpack(args, 1, args.n))
    assert(not ok and err:find('expects no arguments', 1, true))
end
assert(not pcall(tools.check, {{name='invalid'}}))
assert(package.loaded['Test.Builder'] == nil)

local marker = setmetatable({}, {__tostring=function() error('COERCED') end})
local bodies = 0
local selected = {{name='selected', run=function(t)
    bodies = bodies + 1
    t:ok(true, 'selected')
end}}
package.preload['Test.Builder'] = function() error(marker, 0) end
local ok, err = pcall(tools.check, selected)
assert(not ok and rawequal(err, marker) and bodies == 0)
package.preload['Test.Builder'] = nil

local definitions = suite.cases(summary.count)
local workspace = tools.check(definitions)
assert(workspace.stats().success and workspace.stats().assertions == 8)
for i, record in ipairs(workspace.cases) do
    assert(rawequal(record.definition, definitions[i]))
    assert(rawequal(record.run, definitions[i].run))
end
local child = workspace.cases[1].data
child.curr_test = child.curr_test + 4
assert(workspace.stats().assertions == 12)
workspace.chunks[#workspace.chunks + 1] = 'EDITED_CHUNK'
assert(workspace.output():find('EDITED_CHUNK', 1, true))
local again = tools.check(definitions)
assert(not rawequal(again, workspace) and not rawequal(again.builder, workspace.builder))
assert(again.stats().assertions == 8 and workspace.stats().assertions == 12)

local original_run, original_stdout = tools.run, io.stdout
local captured, writes, flushes = nil, {}, 0
tools.run = function(...)
    local values = table.pack(original_run(...))
    assert(values.n == 1)
    captured = values[1]
    return captured
end
io.stdout = {write=function(self, text) writes[#writes + 1]=text;return self end,
             flush=function() flushes=flushes+1;return true end}
local result = table.pack(tasks.test())
assert(result.n == 1 and rawequal(result[1], captured) and captured.stats().success)
assert(#writes == 1 and flushes == 1 and writes[1] == captured.describe() .. '\n')
tools.run, io.stdout = original_run, original_stdout

local effects, retained = 0, nil
ok, err = pcall(tools.check, {
    {name='unexpected', run=function(t)
        effects=effects+1;retained=t.data;t:ok(true, 'prior');error(marker, 0)
    end},
    {name='later', run=function() error('LATER_CASE_RAN') end},
})
assert(not ok and rawequal(err, marker) and effects == 1 and retained.curr_test == 1)
local failed = tools.check({{name='false', run=function(t) t:ok(false, 'expected') end}})
assert(not failed.stats().success and failed.stats().failed == 1)
assert(failed.output():find('not ok', 1, true))

for _, phase in ipairs({'write', 'flush'}) do
    local accepted = {}
    io.stdout = {write=function(self, text)
        accepted[#accepted+1]=text
        if phase == 'write' then return nil, marker end
        return self
    end, flush=function() return nil, marker end}
    ok, err = pcall(tools.run, selected)
    io.stdout = original_stdout
    assert(not ok and rawequal(err, marker) and #accepted == 1)
end
assert(bodies == 2)
local file = assert(io.open('caller.txt', 'rb'))
local text = assert(file:read('a'));assert(file:close())
assert(text == 'CALLER_DATA')
local fresh = tools.check({{name='caller', run=function(t) t:ok(text=='CALLER_DATA', 'cwd') end}})
assert(fresh.stats().success)
if not _G.repl then assert(package.loaded.fennel == nil) end
print('TESTING_DELIVERY_OK ' .. _VERSION)
