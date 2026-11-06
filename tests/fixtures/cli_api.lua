-- Shared adapter corpus: Fino runtime and a relocated ordinary-Lua module tree.
local cli = require("fino.cli")
local spec = {name="demo",operand="FILE",options={
  {name="help",short="h",kind="flag",description="Show help."},
  {name="format",short="f",kind="string",metavar="FORMAT"},
}}
local print_before, exit_before, open_before, write_before, stderr_before, require_before, debug_before =
  print, os.exit, io.open, io.write, io.stderr, require, debug
local effects = 0
local function forbidden()
  effects = effects + 1
  error("unexpected adapter effect", 0)
end
print, os.exit, io.open, io.write, require, debug = forbidden, forbidden, forbidden, forbidden, forbidden, nil
io.stderr = {write=forbidden}
local ok, problem = pcall(function()
  local r,e = cli.parse(spec,{[0]="script",[-1]="lua",n=4,"first","--format=json","same","same"})
  assert(r and e == nil and r.options.help == false and r.options.format == "json")
  assert(#r.arguments == 3 and r.arguments[2] == r.arguments[3])
  assert(select("#",cli.parse(spec,{})) == 2)
  r,e = cli.parse(spec,{"--help"})
  assert(r.options.help and #r.arguments == 0 and e == nil)
  r,e = cli.parse(spec,{"--help","--unknown"})
  assert(r == nil and e.kind == "argument" and #e.message > 0)
  r,e = cli.parse(spec,{"--","--help","café file",""})
  assert(r.options.help == false and r.arguments[1] == "--help" and r.arguments[3] == "")
  assert(cli.help(spec):find("Usage: demo",1,true))
  assert(cli.help(spec):find("\n   FILE",1,true))
  assert(not cli.help(spec):find("_fino_operands",1,true))
  assert(not pcall(cli.parse,spec,{[2]="hole"}))
  assert(not pcall(cli.parse,spec,{"x",n=false}))
  assert(not pcall(cli.help,{name="bad",options={{name="x",kind="flag",action=forbidden}}}))
end)
print, os.exit, io.open, io.write, io.stderr, require, debug =
  print_before, exit_before, open_before, write_before, stderr_before, require_before, debug_before
assert(effects == 0)
assert(ok, problem)
print("CLI_API: inert parse/help, explicit argv, fixed arity, returned failures, raw validation")
