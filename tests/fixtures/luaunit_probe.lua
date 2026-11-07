-- Raw upstream qualification only. Each mode runs in an isolated process.
local engine_path, summary_path, mode = ...
package.path = engine_path:gsub('luaunit.lua$', '?.lua')
package.cpath = ''
local original_exit = os.exit
local original_assert = _G.assertEquals
if mode == 'captured-argv' then
    arg = {'--fino-qualification-invalid-option'}
end
local unit = require('luaunit')
assert(unit.VERSION == '3.5')
assert(os.exit ~= original_exit and unit.oldOsExit == original_exit)
assert(_G.assertEquals == original_assert)
assert(rawequal(require('luaunit'), unit))
local runner = unit.LuaUnit.new()
runner:setOutputType('NIL')
if mode == 'captured-argv' then
    arg = {}
    print('BEFORE_CAPTURED_ARGV')
    runner:runSuiteByInstances({{'testNever', function() error('BODY_RAN') end}})
    print('AFTER_CAPTURED_ARGV')
    return
end
local summary = assert(loadfile(summary_path))()
local effects = {}
local corrected = false
local cases = {
    {'testEmpty', function()
        effects[#effects + 1] = 'empty'
        unit.assertEquals(summary.count('', 'empty').lines, 0)
    end},
    {'testLines', function()
        effects[#effects + 1] = 'lines'
        unit.assertEquals(summary.count('one\ntwo', 'lines').lines, corrected and 2 or 99)
    end},
    {'testUnicode', function()
        effects[#effects + 1] = 'unicode'
        unit.assertEquals(summary.count('café\n', 'unicode').bytes, 6)
    end},
    {'testTrailingNewline', function()
        effects[#effects + 1] = 'trailing'
        unit.assertEquals(summary.count('one\ntwo\n', 'trailing').lines, 2)
    end},
    {'testInvalidArgument', function()
        effects[#effects + 1] = 'invalid'
        unit.assertErrorMsgContains('summary.count expects text', summary.count, false, 'bad')
    end},
}
local failed = runner:runSuiteByInstancesNoCmdLineParsing(cases)
assert(failed == 1 and #effects == 5)
assert(table.concat(effects, ',') == 'empty,lines,unicode,trailing,invalid')
local node = runner.result.allTests[2]
if debug == nil then
    assert(node.status == 'ERROR' and node.msg == 'error in error handling')
    assert(runner.result.failureCount == 0 and runner.result.errorCount == 1)
else
    assert(node.status == 'FAIL' and node.msg:find('99', 1, true))
    assert(runner.result.failureCount == 1 and runner.result.errorCount == 0)
end
print('RAW_FAILURE ' .. node.status .. ' ' .. node.msg:gsub('\n', '|'))
corrected = true
local reused, reuse_error = pcall(runner.runSuiteByInstancesNoCmdLineParsing, runner, cases)
assert(not reused and reuse_error:find('currentClassNode', 1, true))
runner:unregisterSuite()
print('RAW_RUNNER_REUSE currentClassNode')
runner = unit.LuaUnit.new()
runner:setOutputType('NIL')
assert(runner:runSuiteByInstancesNoCmdLineParsing(cases) == 0)
assert(#effects == 10 and runner.result.successCount == 5)
assert(#unit.LuaUnit.instances == 0)
local marker = {}
local observed = runner:protectedCall(nil, function() error(marker, 0) end, 'testObject')
assert(observed.status == 'ERROR' and type(observed.msg) == 'string')
assert(not rawequal(observed.msg, marker))
if debug == nil then
    assert(observed.msg == 'error in error handling')
end
print('RAW_OBJECT ' .. observed.msg)
-- An explicit no-parse list ignores argv, but the documented parsing entry
-- captures argv during module import and exits on an invalid option.
arg = {'--ignored-by-explicit-no-parse'}
runner = unit.LuaUnit.new()
runner:setOutputType('NIL')
assert(runner:runSuiteByInstancesNoCmdLineParsing({cases[1]}) == 0)
assert(runner.result.runCount == 1)
local before_reload = os.exit
package.loaded.luaunit = nil
local reloaded = require('luaunit')
assert(reloaded ~= unit and os.exit ~= before_reload and reloaded.oldOsExit == before_reload)
print('LUAUNIT_RAW_PASS ' .. _VERSION)
