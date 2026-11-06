local function finite_3f(value)
  return ((type(value) == "number") and (value == value) and (value > ( - math.huge)) and (value < math.huge))
end
local function integer_3f(value)
  return (finite_3f(value) and ((value % 1) == 0))
end
local function token_3f(value)
  return ((type(value) == "string") and (#value <= 1024))
end
local function named_3f(value)
  return (token_3f(value) and (#value > 0))
end
local function usage(code)
  local function _1_(_)
    return ("schema-usage: " .. code)
  end
  return error(setmetatable({kind = "schema-usage", code = code, path = {}}, {__tostring = _1_}), 0)
end
local function dense_size(value, ceiling)
  if (type(value) == "table") then
    local count = 0
    local key = next(value)
    local valid = true
    while ((key ~= nil) and valid) do
      count = (count + 1)
      if ((count > ceiling) or not integer_3f(key) or (key < 1) or (key > ceiling)) then
        valid = false
      else
      end
      key = next(value, key)
    end
    if valid then
      for i = 1, count do
        if (rawget(value, i) == nil) then
          valid = false
        else
        end
      end
    else
    end
    return (valid and count)
  else
    return nil
  end
end
local function path_size(path)
  local count = dense_size(path, 256)
  if count then
    local valid = true
    for i = 1, count do
      local item = rawget(path, i)
      if not (token_3f(item) or (integer_3f(item) and (item > 0))) then
        valid = false
      else
      end
    end
    return (valid and count)
  else
    return nil
  end
end
local function read_labels(options)
  local labels = {}
  if (options ~= nil) then
    if (type(options) ~= "table") then
      usage("invalid-diagnostic-options")
    else
    end
    for phase, entries in next, options do
      if (((phase ~= "args") and (phase ~= "returns")) or (type(entries) ~= "table")) then
        usage("invalid-diagnostic-options")
      else
      end
      local snapshot = {}
      local count = 0
      for slot, label in next, entries do
        count = (count + 1)
        if ((count > 128) or not integer_3f(slot) or (slot < 1) or (slot > 128) or not named_3f(label)) then
          usage("invalid-diagnostic-label")
        else
        end
        snapshot[slot] = label
      end
      labels[phase] = snapshot
    end
  else
  end
  return labels
end
local function escaped(text)
  local function _12_(char)
    if (char == "\\") then
      return "\\\\"
    elseif (char == "\"") then
      return "\\\""
    else
      return string.format("\\x%02x", string.byte(char))
    end
  end
  return string.gsub(text, "[%z\1-\31\127-\255\\\"]", _12_)
end
local function identifier_3f(text)
  return string.match(text, "^[A-Za-z_][A-Za-z0-9_-]*$")
end
local function display_token(text)
  if identifier_3f(text) then
    return text
  else
    return ("\"" .. escaped(text) .. "\"")
  end
end
local function integer_text(value)
  if (math.type and (math.type(value) == "integer")) then
    return tostring(value)
  else
    return string.format("%.0f", value)
  end
end
local function writer(limit, marker)
  local text = ""
  local stopped = false
  local function _16_(part)
    if not stopped then
      if ((#text + #part) <= limit) then
        text = (text .. part)
        return nil
      else
        text = (string.sub((text .. part), 1, (limit - #marker)) .. marker)
        stopped = true
        return nil
      end
    else
      return nil
    end
  end
  local function _19_()
    return text
  end
  local function _20_()
    return stopped
  end
  return {add = _16_, done = _19_, stopped = _20_}
end
local function render_path(path, count, labels)
  local out = writer(4096, "... [path truncated]")
  local start = 1
  local has_prefix = false
  local phase = rawget(path, 1)
  local slot = rawget(path, 2)
  local names = ((type(phase) == "string") and rawget(labels, phase))
  local label = (names and (slot ~= nil) and rawget(names, slot))
  if label then
    local function _21_()
      if identifier_3f(label) then
        return label
      else
        return ("[\"" .. escaped(label) .. "\"]")
      end
    end
    out.add(_21_())
    has_prefix = true
    start = 3
  else
  end
  for i = start, count do
    local key = rawget(path, i)
    local function _25_()
      if (type(key) == "number") then
        return ("[" .. integer_text(key) .. "]")
      elseif identifier_3f(key) then
        local _23_
        if has_prefix then
          _23_ = "."
        else
          _23_ = ""
        end
        return (_23_ .. key)
      else
        return ("[\"" .. escaped(key) .. "\"]")
      end
    end
    out.add(_25_())
    has_prefix = true
  end
  if (count == 0) then
    return "<root>"
  else
    return out.done()
  end
end
local function path_text(path, options)
  local labels = read_labels(options)
  local count = path_size(path)
  if not count then
    usage("invalid-diagnostic-path")
  else
  end
  return render_path(path, count, labels)
end
local function problems_size(problems)
  local count = dense_size(problems, 128)
  if (count and (count > 0)) then
    local valid = true
    for i = 1, count do
      local problem = rawget(problems, i)
      if (type(problem) ~= "table") then
        valid = false
      else
        local bound = rawget(problem, "limit")
        local omitted = rawget(problem, "key-omitted")
        if not (path_size(rawget(problem, "path")) and named_3f(rawget(problem, "code")) and named_3f(rawget(problem, "expected")) and ((bound == nil) or finite_3f(bound)) and ((omitted == nil) or (type(omitted) == "boolean"))) then
          valid = false
        else
        end
      end
    end
    return (valid and count)
  else
    return nil
  end
end
local kinds = {["schema-validation"] = true, ["schema-contract"] = true, ["schema-definition"] = true, ["schema-definition-limit"] = true, ["schema-validation-limit"] = true, ["schema-contract-limit"] = true, ["schema-usage"] = true}
local function render_report(report, labels, count)
  local kind = rawget(report, "kind")
  local contract = (kind == "schema-contract")
  local validation = (kind == "schema-validation")
  local code = rawget(report, "code")
  local path = rawget(report, "path")
  local names
  if (contract or (kind == "schema-contract-limit")) then
    names = labels
  else
    names = {}
  end
  local problems = rawget(report, "problems")
  local blame = rawget(report, "blame")
  local role = rawget(report, "role")
  local expected = rawget(report, "expected")
  local actual = rawget(report, "actual")
  local arity = (contract and (code == "arity-mismatch"))
  local out = writer(16384, "\n... diagnostic output truncated")
  local function _32_()
    if validation then
      return "invalid data"
    elseif contract then
      return ("contract violation: " .. display_token(blame) .. " at " .. render_path(path, path_size(path), names) .. " (" .. role .. ")")
    elseif ((kind == "schema-validation-limit") or (kind == "schema-contract-limit")) then
      return ("validation incomplete: " .. display_token(code) .. " at " .. render_path(path, path_size(path), names))
    else
      return (kind .. ": " .. display_token(code) .. " at " .. render_path(path, path_size(path), names))
    end
  end
  out.add(_32_())
  if arity then
    out.add(("\n  expected " .. integer_text(expected) .. " values, got " .. integer_text(actual)))
  else
  end
  if (count and not arity) then
    local i = 1
    while ((i <= count) and not out.stopped()) do
      local problem = rawget(problems, i)
      local location = rawget(problem, "path")
      local bound = rawget(problem, "limit")
      local _34_
      if (bound ~= nil) then
        _34_ = ("; limit=" .. tostring(bound))
      else
        _34_ = ""
      end
      local _36_
      if rawget(problem, "key-omitted") then
        _36_ = " [key omitted]"
      else
        _36_ = ""
      end
      out.add(("\n  " .. render_path(location, path_size(location), names) .. ": " .. display_token(rawget(problem, "code")) .. " (expected " .. display_token(rawget(problem, "expected")) .. _34_ .. ")" .. _36_))
      i = (i + 1)
    end
  else
  end
  if (contract and not arity and not count) then
    out.add(("\n  " .. display_token(code)))
  else
  end
  if (count and rawget(report, "truncated")) then
    out.add("\n  report stopped at the problem limit")
  else
  end
  return out.done()
end
local function format_report(report, options)
  local labels = read_labels(options)
  local kind = ((type(report) == "table") and rawget(report, "kind"))
  if rawget(kinds, kind) then
    local contract = (kind == "schema-contract")
    local validation = (kind == "schema-validation")
    local code = rawget(report, "code")
    local problems = rawget(report, "problems")
    local count = ((problems ~= nil) and problems_size(problems))
    local role = rawget(report, "role")
    local phase = rawget(report, "phase")
    local expected = rawget(report, "expected")
    local actual = rawget(report, "actual")
    if ((validation or (named_3f(code) and path_size(rawget(report, "path")))) and ((not validation and (problems == nil)) or (count and (type(rawget(report, "truncated")) == "boolean"))) and (not contract or (named_3f(rawget(report, "blame")) and ((role == "caller") or (role == "provider")) and ((phase == "args") or (phase == "returns") or (phase == "wrap")) and ((code ~= "invalid-value") or count) and ((code ~= "arity-mismatch") or (integer_3f(expected) and (expected >= 0) and integer_3f(actual) and (actual >= 0)))))) then
      return render_report(report, labels, count)
    else
      return nil
    end
  else
    return nil
  end
end
return {path = path_text, format = format_report}