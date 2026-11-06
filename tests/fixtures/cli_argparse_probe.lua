-- Qualification probe only; not the proposed fino.cli adapter or public API.
local source, mode = assert(arg[1]), arg[2] or "safe"
local argparse = assert(loadfile(source))()
assert(argparse.version == "0.7.2")

if mode == "default-help" then
  print("DEFAULT_BEFORE")
  argparse("report"):pparse({"--help"})
  print("DEFAULT_AFTER_MUST_NOT_APPEAR")
  return
elseif mode == "default-error" then
  print("DEFAULT_BEFORE")
  argparse("report"):parse({"--unknown"})
  print("DEFAULT_AFTER_MUST_NOT_APPEAR")
  return
end
assert(mode == "safe")

local function parser()
  local p = argparse("report", "Report explicit files."):add_help(false)
  p:flag("-h --help", "Return help text."):target("help"):overwrite(false)
  p:flag("-v --verbose", "A boolean qualification option."):target("verbose"):overwrite(false)
  p:option("-f --format", "A string qualification option."):target("format"):overwrite(false)
  p:argument("files", "Explicit input paths."):argname("FILE"):args("*")
  return p
end

-- Pin-specific bridge sketch. Unlike pparse's traceback handler, this retains
-- unexpected error objects and needs no debug library. Not the public adapter.
local function protected_parse(p, argv)
  local marker, expected = {}, nil
  local ok, result = pcall(p._parse, p, argv, function(_, message)
    expected = message
    error(marker, 0)
  end)
  if ok then return true, result end
  if result == marker then return false, expected end
  error(result, 0)
end

local print_before, exit_before = print, os.exit
local open_before, write_before, stderr_before = io.open, io.write, io.stderr
local require_before = require
local effects = 0
local function forbidden()
  effects = effects + 1
  error("parser/help effect", 0)
end
print, os.exit, io.open, io.write, require = forbidden, forbidden, forbidden, forbidden, forbidden
io.stderr = {write=forbidden}
local ok, problem = pcall(function()
  local p = parser()
  local help = p:get_help()
  assert(help:find("Usage: report",1,true) and help:find("--help",1,true))
  assert(help:find("FILE",1,true) and help:find("--format",1,true))
  local success, r = p:pparse({"--help"})
  assert(success and r.help == true and #r.files == 0)
  success, r = protected_parse(parser(), {})
  assert(success and r.help == nil and #r.files == 0)

  local argv = {"café notes", "-v", "--format=json", "same", "same"}
  local before = table.concat(argv, "|")
  success, r = protected_parse(parser(), argv)
  assert(success and r.verbose == true and r.format == "json")
  assert(#r.files == 3 and r.files[1] == "café notes" and r.files[2] == r.files[3])
  assert(table.concat(argv, "|") == before)
  success, r = protected_parse(parser(), {"--", "--help", "-17", ""})
  assert(success and r.help == nil and #r.files == 3 and r.files[3] == "")
  success, r = protected_parse(parser(), {"-vh", "-fjson"})
  assert(success and r.verbose and r.help and r.format == "json")
  success, r = protected_parse(parser(), {"--format=-value"})
  assert(success and r.format == "-value")
  success, r = protected_parse(parser(), {"--format", ""})
  assert(success and r.format == "")

  for _, argv in ipairs({{"--unknown"}, {"--help", "--unknown"}, {"--format"},
                        {"--format", "--help"}, {"--help=false"}, {"-17"},
                        {"--form", "json"}, {"-v", "-v"},
                        {"--format", "a", "--format", "b"}}) do
    local success, message = protected_parse(parser(), argv)
    assert(success == false and type(message) == "string" and #message > 0)
  end
  -- The future adapter must validate/snapshot argv; upstream alone truncates a
  -- sparse input at its hole. This is not an acceptable public fino.cli contract.
  success, r = protected_parse(parser(), {[1]="first", [3]="silently-skipped"})
  assert(success and #r.files == 1)
  local tagged = {}
  local p = parser()
  p:flag("--boom"):action(function() error(tagged, 0) end)
  local ok, caught = pcall(p.pparse, p, {"--boom"})
  assert(not ok and caught ~= tagged) -- upstream normalizes/stringifies it
  ok, caught = pcall(protected_parse, p, {"--boom"})
  assert(not ok and rawequal(caught, tagged))
end)
print, os.exit, io.open, io.write, io.stderr, require =
  print_before, exit_before, open_before, write_before, stderr_before, require_before
assert(effects == 0, "unexpected parse/help effect")
assert(ok, problem)
print("ARGPARSE_SAFE: inert help/errors; aliases, strings, --, duplicates, Unicode; identity-preserving bridge; sparse-argv adapter required")
