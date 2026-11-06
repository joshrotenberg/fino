-- Pure Lua boundary over the pinned engine; no terminal, host exit or output.
local argparse = require("fino._argparse")
-- Capture the private class once. Its constructor makes fresh state without
-- consulting the engine factory's captured/default global command line.
local Parser = getmetatable(argparse("fino.cli"))
local next, rawget, type, error, pcall, select = next, rawget, type, error, pcall, select
local cli = {}

local function invalid(message)
  error("fino.cli: " .. message, 0)
end

local function text(value, label, nonempty)
  if type(value) ~= "string" or (nonempty and value == "") then
    invalid(label .. " must be " .. (nonempty and "a nonempty string" or "a string"))
  end
  return value
end

local function record(value, fields, label)
  if type(value) ~= "table" then invalid(label .. " must be a table") end
  local result = {}
  for key, item in next, value do
    if type(key) ~= "string" or not fields[key] then
      invalid(label .. " has an unknown field")
    end
    result[key] = item
  end
  return result
end

local function sequence(value, metadata, label)
  if type(value) ~= "table" then invalid(label .. " must be a dense table") end
  local result, count, maximum = {}, 0, 0
  for key, item in next, value do
    if type(key) == "number" and key % 1 == 0 then
      if key > 0 then
        result[key], count = item, count + 1
        if key > maximum then maximum = key end
      elseif not metadata then
        invalid(label .. " keys must be positive integers")
      end
    elseif not (metadata and key == "n") then
      invalid(label .. " has an invalid key")
    end
  end
  if maximum ~= count then invalid(label .. " must not contain holes") end
  local n
  if metadata then n = rawget(value, "n") end
  if n ~= nil and (type(n) ~= "number" or n ~= count) then
    invalid(label .. ".n must equal its token count")
  end
  return result
end

local spec_fields = {name=true, description=true, operand=true, options=true}
local option_fields = {name=true, short=true, kind=true, description=true, metavar=true}

local function declaration(value)
  local spec = record(value, spec_fields, "spec")
  spec.name = text(spec.name, "spec.name", true)
  spec.description = spec.description == nil and "" or text(spec.description, "spec.description")
  spec.operand = spec.operand == nil and "ARG" or text(spec.operand, "spec.operand", true)
  spec.options = sequence(spec.options == nil and {} or spec.options, false, "spec.options")
  local names, shorts = {}, {}
  for index, option in ipairs(spec.options) do
    option = record(option, option_fields, "option")
    local name = text(option.name, "option.name", true)
    if not name:match("^[a-z][a-z0-9-]*$") or names[name] then
      invalid("option names must be unique lowercase long names")
    end
    names[name] = true
    if option.short ~= nil then
      local short = text(option.short, "option.short", true)
      if not short:match("^[A-Za-z]$") or shorts[short] then
        invalid("short aliases must be unique ASCII letters")
      end
      shorts[short] = true
    end
    if option.kind ~= "flag" and option.kind ~= "string" then
      invalid("option.kind must be flag or string")
    end
    option.description = option.description == nil and "" or text(option.description, "option.description")
    if option.metavar ~= nil then
      if option.kind ~= "string" then invalid("only string options accept metavar") end
      text(option.metavar, "option.metavar", true)
    end
    spec.options[index] = option
  end
  return spec
end

local function parser(spec)
  local p = Parser(spec.name, spec.description):add_help(false)
  for _, option in ipairs(spec.options) do
    local aliases = (option.short and "-" .. option.short .. " " or "") .. "--" .. option.name
    local item
    if option.kind == "flag" then
      item = p:flag(aliases, option.description)
    else
      item = p:option(aliases, option.description):argname(option.metavar or option.name:upper())
    end
    item:target(option.name):overwrite(false)
  end
  -- The public name appears in help; only the result target is private.
  -- Leading underscore cannot collide with an allowed long option name.
  p:argument(spec.operand):target("_fino_operands"):argname(spec.operand):args("*")
  return p
end

function cli.parse(...)
  if select("#", ...) ~= 2 then invalid("parse expects spec and argv") end
  local spec, argv = ...
  spec = declaration(spec)
  argv = sequence(argv, true, "argv")
  for _, token in ipairs(argv) do text(token, "argv token") end
  local p = parser(spec)
  local marker, expected = {}, nil
  -- Do not use pparse: it stringifies unexpected errors/host interruption.
  local ok, result = pcall(p._parse, p, argv, function(_, message)
    expected = message
    error(marker, 0)
  end)
  if not ok then
    if result == marker then return nil, {kind="argument", message=expected} end
    error(result, 0)
  end
  local options = {}
  for _, option in ipairs(spec.options) do
    local value = result[option.name]
    if value == nil and option.kind == "flag" then value = false end
    options[option.name] = value
  end
  return {options=options, arguments=result._fino_operands}, nil
end

function cli.help(...)
  if select("#", ...) ~= 1 then invalid("help expects spec") end
  return parser(declaration(...)):get_help()
end

return cli
