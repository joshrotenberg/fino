-- Portable boundary over the qualified Tinytoml snapshot; no I/O or parser fork.
local engine = require("fino._tinytoml")
local next, rawget, type, getmetatable = next, rawget, type, getmetatable
local pcall, error, rawequal, select = pcall, error, rawequal, select
local utf8len, format, tostring = utf8.len, string.format, tostring
local MAX_BYTES, MAX_DEPTH = 16 * 1024 * 1024, 128
local toml = {}

local function usage(message) error("fino.toml: " .. message, 0) end
local function string_value(value, fail)
  if not utf8len(value) then fail("strings and keys must contain valid UTF-8") end
  return value
end
local function locale(fail)
  if tostring(0.5) ~= "0.5" or format("%.1f", 0.5) ~= "0.5" then
    fail("TOML requires a dot-decimal numeric locale")
  end
end

local function snapshot(value, fail, active, depth)
  local kind = type(value)
  if kind == "string" then return string_value(value, fail) end
  if kind == "number" or kind == "boolean" then return value end
  if kind ~= "table" then fail("unsupported TOML value type: " .. kind) end
  if engine.kind(value) == "temporal" then
    local text = rawget(value, "text")
    if type(text) == "string" then
      if #text > MAX_BYTES then fail("temporal text exceeds 16 MiB") end
      string_value(text, fail)
    end
    return engine.temporal_copy(value, fail)
  end
  if depth >= MAX_DEPTH then fail("TOML container depth exceeds 128") end
  if active[value] then fail("TOML values must not contain cycles") end
  local shape = engine.shape(value, nil, fail)
  local copy = shape == "array" and engine.array() or engine.object()
  active[value] = true
  for key, item in next, value do
    if type(key) == "string" then string_value(key, fail) end
    copy[key] = snapshot(item, fail, active, depth + 1)
  end
  active[value] = nil
  return copy
end

local function attempt(kind, operation)
  local marker, failure = {}, nil
  local ok, result = pcall(operation, function(message, line)
    failure = {kind=kind, message=message}
    if line ~= nil then failure.line = line end
    error(marker, 0)
  end)
  if ok then return result, nil end
  if rawequal(result, marker) then return nil, failure end
  -- Expected failures use only the private callback, never string matching.
  error(result, 0)
end

function toml.decode(...)
  if select("#", ...) ~= 1 or type((...)) ~= "string" then usage("decode expects one string") end
  local text = ...
  return attempt("decode", function(fail)
    locale(fail)
    if #text > MAX_BYTES then fail("TOML input exceeds 16 MiB") end
    string_value(text, fail)
    local value = engine.parse(text, {load_from_string=true, max_filesize=MAX_BYTES,
      max_nesting_depth=MAX_DEPTH + 1, failure=fail})
    return snapshot(value, fail, {}, 0)
  end)
end

function toml.encode(...)
  if select("#", ...) ~= 1 then usage("encode expects one value") end
  local value = ...
  return attempt("encode", function(fail)
    locale(fail)
    if engine.shape(value, nil, fail) ~= "object" then fail("TOML document root must be an object") end
    local plain = snapshot(value, fail, {}, 0)
    local text = engine.encode(plain, {preserve_errors=true})
    if #text > MAX_BYTES then fail("encoded TOML exceeds 16 MiB") end
    return text
  end)
end

local function container(kind, ...)
  if select("#", ...) > 1 then usage(kind .. " expects at most one table") end
  local value = ...
  if value == nil then value = {} end
  engine.shape(value, kind, usage)
  for key in next, value do
    if type(key) == "string" then string_value(key, usage) end
  end
  return engine[kind](value)
end
function toml.array(...) return container("array", ...) end
function toml.object(...) return container("object", ...) end
function toml.temporal(...)
  if select("#", ...) ~= 2 then usage("temporal expects kind and text") end
  local kind, text = ...
  if type(kind) ~= "string" or type(text) ~= "string" then usage("temporal expects kind and text strings") end
  if #text > MAX_BYTES then usage("temporal text exceeds 16 MiB") end
  string_value(text, usage)
  return engine.temporal(kind, text, usage)
end

return toml
