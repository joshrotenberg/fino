-- Pure Lua boundary over unchanged Lunajson factories; no parser/encoder fork.
local newdecoder = require("fino._lunajson_decoder")
local newencoder = require("fino._lunajson_encoder")
local next, rawget, rawequal, type, getmetatable = next, rawget, rawequal, type, getmetatable
local error, pcall, select, tostring = error, pcall, select, tostring
local utf8len, huge = utf8.len, math.huge
local MAX_BYTES, MAX_DEPTH, MAX_INTEGER = 16 * 1024 * 1024, 128, 9007199254740991
local json = {}
json.null = setmetatable({}, {__metatable="fino.json.null", __tostring=function() return "json.null" end})
local null = json.null
-- Preserve empty-array kind without public length fields or metatables. Weak
-- keys do not retain decoded values; normal Lua insertion/removal stays usable.
local arrays = setmetatable({}, {__mode="k"})

local function api_error(message)
  error("fino.json: " .. message, 0)
end

local function string_value(value, fail)
  if not utf8len(value) then fail("strings and keys must contain valid UTF-8") end
  return value
end

-- Inspect only raw entries. Engine defaults otherwise truncate sparse/mixed
-- arrays and invoke table metamethods; the validated snapshot avoids both.
local function shape(value, fail, force, from_engine)
  if type(value) ~= "table" or getmetatable(value) ~= nil then
    fail("containers must be plain tables without metatables")
  end
  local count, maximum, strings = 0, 0, 0
  local length
  if from_engine then length = rawget(value, 0) end
  if length ~= nil and (type(length) ~= "number" or length < 0 or
      length > MAX_INTEGER or length % 1 ~= 0) then
    fail("array [0] must be a nonnegative integer length")
  end
  for key in next, value do
    if type(key) == "number" then
      if key ~= 0 or not from_engine then
        if key < 1 or key % 1 ~= 0 then fail("array keys must be positive integers") end
        count = count + 1
        if key > maximum then maximum = key end
      end
    elseif type(key) == "string" then
      string_value(key, fail)
      strings = strings + 1
    else
      fail("object keys must be strings")
    end
  end
  local array = force == "array" or arrays[value] or length ~= nil or count > 0
  if force == "object" then
    if length ~= nil or count > 0 then fail("object keys must be strings") end
    array = false
  end
  if array then
    if strings > 0 then fail("mixed array and object keys are not supported") end
    if count ~= maximum or (length ~= nil and length ~= count) then
      fail("arrays must be dense; use json.null for null elements")
    end
  end
  return array, count
end

local function snapshot(value, fail, active, depth, from_engine)
  if rawequal(value, null) then return null end
  local kind = type(value)
  if kind == "boolean" then return value end
  if kind == "string" then return string_value(value, fail) end
  if kind == "number" then
    if value ~= value or value == huge or value == -huge then fail("numbers must be finite") end
    if value % 1 == 0 and (value > MAX_INTEGER or value < -MAX_INTEGER) then
      fail("integral numbers must be within +/-9007199254740991; use strings for larger values")
    end
    return value
  end
  if kind ~= "table" then fail("unsupported JSON value type: " .. kind) end
  if depth >= MAX_DEPTH then fail("JSON container depth exceeds 128") end
  if active[value] then fail("JSON values must not contain cycles") end
  local array, count = shape(value, fail, nil, from_engine)
  local copy = {}
  active[value] = true
  if array then
    if from_engine then arrays[copy] = true else copy[0] = count end
    for index = 1, count do copy[index] = snapshot(rawget(value, index), fail, active, depth + 1, from_engine) end
  else
    for key, item in next, value do copy[key] = snapshot(item, fail, active, depth + 1, from_engine) end
  end
  active[value] = nil
  return copy
end

local function attempt(kind, operation)
  local marker, message = {}, nil
  local ok, result = pcall(operation, function(text)
    message = text
    error(marker, 0)
  end)
  if ok then return result, nil end
  if rawequal(result, marker) then return nil, {kind=kind, message=message} end
  if kind == "decode" and type(result) == "string" then
    -- Only the pinned decoder's known grammar errors are ordinary failures.
    -- Do not stringify unexpected error objects, including host interruption.
    local parsed = result:match("(parse error at %d+: .*)")
    if parsed then return nil, {kind=kind, message=parsed} end
  end
  error(result, 0)
end

function json.encode(...)
  if select("#", ...) ~= 1 then api_error("encode expects one value") end
  local value = ...
  return attempt("encode", function(fail)
    if tostring(0.5) ~= "0.5" then fail("JSON requires a dot-decimal numeric locale (for example C)") end
    local plain = snapshot(value, fail, {}, 0)
    local text = newencoder()(plain, null)
    if #text > MAX_BYTES then fail("encoded JSON exceeds 16 MiB") end
    return text
  end)
end

function json.decode(...)
  if select("#", ...) ~= 1 or type((...)) ~= "string" then api_error("decode expects one string") end
  local text = ...
  return attempt("decode", function(fail)
    if tostring(0.5) ~= "0.5" then fail("JSON requires a dot-decimal numeric locale (for example C)") end
    if #text > MAX_BYTES then fail("JSON input exceeds 16 MiB") end
    string_value(text, fail)
    local value = newdecoder()(text, nil, null, true)
    return snapshot(value, fail, {}, 0, true)
  end)
end

local function container(kind, ...)
  if select("#", ...) > 1 then api_error(kind .. " expects at most one table") end
  local values = ...
  if values == nil then values = {} end
  local array, count = shape(values, api_error, kind)
  local copy = {}
  if array then
    arrays[copy] = true
    for index = 1, count do copy[index] = rawget(values, index) end
  else
    for key, item in next, values do copy[key] = item end
  end
  return copy
end

function json.array(...) return container("array", ...) end
function json.object(...) return container("object", ...) end

return json
