-- Source tracking for pinned Fennel 1.6.1. The compiler/loader adapters below
-- account for the REPL's saved-local code insertion without changing the vendor.
local fennel = require("fennel")
local compiler = require("fennel.compiler")
local parser = require("fennel.parser")
local specials = require("fennel.specials")
local diagnostics = {}
local load_lua = load
local current, serial = nil, 0
local chunks, order = {}, {}
local snapshots = {}
local contexts = setmetatable({}, {__mode = "k"})
local forwarded = setmetatable({}, {__mode = "k"})
local internal = {['@<fennel>'] = true, ['@<repl-support>'] = true, ['@<diagnostics>'] = true,
  ['@<modules>'] = true}

local function text(value)
  local ok, result = pcall(tostring, value)
  return ok and result or "<unprintable error value>"
end

local function lines(source)
  local result = {}
  for line in (source .. "\n"):gmatch("(.-)\n") do result[#result + 1] = line:gsub("\r$", "") end
  return result
end

local function count_lines(source)
  local _, count = source:gsub("\n", "")
  return count
end

local function source_index(input)
  if not input.starts then
    input.starts, input.lines = {1}, lines(input.text)
    for byte in input.text:gmatch("()\n") do input.starts[#input.starts + 1] = byte + 1 end
  end
  return input.starts, input.lines
end

local function locate(input, byte, column)
  if not input then return end
  byte = math.min(byte, #input.text + 1)
  local starts, source_lines = source_index(input)
  local low, high = 1, #starts
  while low < high do
    local middle = math.floor((low + high + 1) / 2)
    if starts[middle] <= byte then low = middle else high = middle - 1 end
  end
  local line = low
  local loc = {filename = input.filename, line = line, source_line = source_lines[line] or ""}
  if column then
    local previous = input.text:sub(starts[line], byte - 1)
    loc.column = (utf8.len(previous) or #previous) + 1
  end
  return loc
end

local function form_location(form, line, column)
  if not form then return end
  if not form.index then form.index = {text = table.concat(form.bytes)} end
  local starts = source_index(form.index)
  local source, start = form.index.text, starts[line]
  if not start then return end
  if column then
    local ok, offset = pcall(utf8.offset, source, column + 1, start)
    start = (ok and offset) or (#source + 1)
  else
    -- Runtime locations have line precision only. Point at the first byte on it.
    local ending = source:find("\n", start, true) or (#source + 1)
    while start < ending and source:sub(start, start):match("%s") do start = start + 1 end
  end
  local pos = form.positions[start]
  if not pos and start == #source + 1 then
    local last = form.positions[#source]
    if last then pos = {input = last.input, byte = last.byte + 1} end
  end
  return pos and locate(pos.input, pos.byte, column ~= nil)
end

function diagnostics.session(state)
  state.diagnostics = {input_number = 0}
end

function diagnostics.accept(state, source, depth)
  if type(source) ~= "string" then return end
  local data = state.diagnostics
  if depth == 0 or not data.input then
    data.input_number = data.input_number + 1
    local filename = state.options.filename
    if filename == "<repl>" then filename = "<repl:" .. data.input_number .. ">" end
    data.input = {filename = filename, text = ""}
  end
  data.input_pos = #data.input.text
  data.input.text = data.input.text .. source
  data.input.starts, data.input.lines = nil, nil
end

function diagnostics.enter(state) current = state end
function diagnostics.leave() current = nil end

-- Fennel's REPL resets parser coordinates after each form and may retain one
-- lookahead byte. Observe the parser stream and its public parse-form metadata
-- so excerpts keep exact input/file coordinates, including multiple forms.
local parse = parser.parser
parser.parser = function(stream, filename, options)
  local state = current
  if not (state and state.diagnostics.constructing) then return parse(stream, filename, options) end
  local data, form, carry = state.diagnostics
  local observed_options = {}
  for key, value in pairs(options or {}) do observed_options[key] = value end
  local plugins = {}
  for _, plugin in ipairs(observed_options.plugins or {}) do plugins[#plugins + 1] = plugin end
  plugins[#plugins + 1] = {name = "repl-source-tracking", versions = {fennel.version},
    ["parse-form"] = function(_, metadata, _, stack)
      if #stack == 0 then form.metadata = metadata end
    end}
  observed_options.plugins = plugins
  local read, reset = parse(function(parser_state)
    local byte = stream(parser_state)
    if byte then
      data.input_pos = data.input_pos + 1
      form.bytes[#form.bytes + 1] = string.char(byte)
      form.positions[#form.positions + 1] = {input = data.input, byte = data.input_pos}
    end
    return byte
  end, filename, observed_options)
  return function()
    form = {bytes = {}, positions = {}}
    if carry then form.bytes[1], form.positions[1] = carry.char, carry.position end
    local results = table.pack(pcall(read))
    data.form = form
    carry = nil
    -- Bare strings supply start metadata but no byteend and consume no
    -- lookahead. Lists/symbols with an end coordinate may retain one byte.
    if results[1] and form.metadata and form.metadata.byteend
      and #form.bytes > form.metadata.byteend then
      local last = #form.bytes
      if form.bytes[last] ~= "\n" then carry = {char = form.bytes[last], position = form.positions[last]} end
    end
    if not results[1] then error(results[2], 0) end
    return table.unpack(results, 2, results.n)
  end, reset
end

local compile = compiler.compile
compiler.compile = function(ast, opts)
  local code, map = compile(ast, opts)
  if current and opts == current.options then
    current.diagnostics.compiled = {code = code, map = map, form = current.diagnostics.form}
  end
  return code, map
end

-- The native REPL adds at most one prefix line and one saved-bindings line.
-- Validate the exact original lines before accepting any remapped location.
-- If the pinned implementation changes, omit uncertain locations.
local function adjusted_map(code, compiled)
  local original, loaded = lines(compiled.code), lines(code)
  if #original == 1 then return {[1] = compiled.map[1]} end
  local body = compiled.code:match("^(.*)[\n ]return .*$")
  local return_line = body and (count_lines(body) + 2) or (#original + 1)
  for prefix = 0, 1 do
    for binding = 0, 1 do
      if #loaded == #original + prefix + binding then
        local map, valid = {}, true
        for index, line in ipairs(original) do
          local shifted = index + prefix + (index >= return_line and binding or 0)
          if loaded[shifted] ~= line then valid = false; break end
          map[shifted] = compiled.map[index]
        end
        if valid then return map end
      end
    end
  end
  return {}
end

local load_code = specials["load-code"]
local function source_key(kind)
  serial = serial + 1
  return "@<" .. kind .. "-chunk:" .. serial .. ">"
end

local function remember(key, locations, sources)
  chunks[key], snapshots[key] = locations, sources
  order[#order + 1] = key
  if #order > 128 then
    local expired = table.remove(order, 1)
    chunks[expired], snapshots[expired] = nil, nil
  end
end

local function retain(kind, locations, sources)
  local key = source_key(kind)
  remember(key, locations, sources)
  return key
end

specials["load-code"] = function(code, env, filename)
  if current and env == current.env and current.diagnostics.compiled then
    local compiled = current.diagnostics.compiled
    current.diagnostics.compiled = nil
    local locations = {}
    for line, source in pairs(adjusted_map(code, compiled)) do
      if source[2] then locations[line] = form_location(compiled.form, source[2]) end
    end
    local sources = {}
    for _, position in ipairs(compiled.form.positions) do
      sources[position.input.filename] = position.input.text
    end
    local key = retain("repl", locations, sources)
    return load_code(code, env, key)
  end
  local context = contexts[coroutine.running()]
  if context and filename == "@" .. context.filename then
    local locations, source_lines = {}, lines(context.source)
    for line, source in pairs(compiler.sourcemap[filename] or {}) do
      if type(line) == "number" and source[2]
        and (source[1] == context.filename or source[1] == "unknown") then
        locations[line] = {filename = context.filename, line = source[2], source_line = source_lines[source[2]]}
      end
    end
    return load_code(code, env, retain("file", locations, {[context.filename] = context.source}))
  end
  return load_code(code, env, filename)
end

-- Keep the exact source passed to the pinned evaluator, including required
-- modules. A Lua 5.4 close guard restores nested contexts without catching errors
-- or losing the original stack. Contexts are local to each Lua coroutine.
local eval_fennel = fennel.eval
fennel.eval = function(source, options, ...)
  local thread = coroutine.running()
  local previous = contexts[thread]
  local guard <close> = setmetatable({}, {__close = function() contexts[thread] = previous end})
  contexts[thread] = {filename = options and options.filename or "<eval>", source = source}
  return eval_fennel(source, options, ...)
end

-- Equivalent to the pinned dofile body, delegating to the observed eval above.
-- The installed Fennel searcher resolves this public dofile at invocation time.
fennel.dofile = function(filename, options, ...)
  local opts = {}
  for key, value in pairs(options or {}) do opts[key] = value end
  local file = assert(io.open(filename, "rb"))
  local source, failure = file:read("*a")
  file:close()
  assert(source, failure)
  opts.filename = filename
  return fennel.eval(source, opts, ...)
end

function diagnostics.definition(value)
  local info = diagnostics.function_info(value)
  if info.what == "C" then return {status = "native", reason = "Native binding; no language source."} end
  local map, sources = chunks[info.source], snapshots[info.source]
  if map then
    local first, last
    for line = info.line or 0, info.last_line or info.line or 0 do
      local location = map[line]
      if location then
        first = first or location
        if not last or (location.filename == first.filename and location.line > last.line) then last = location end
      end
    end
    if not first or not last or first.filename ~= last.filename or last.line < first.line then
      return {status = "unavailable", reason = "Definition has no reliable source mapping."}
    end
    local source = sources and sources[first.filename]
    if not source then return {status = "unavailable", reason = "Source snapshot unavailable."} end
    local all_lines, excerpt = lines(source), {}
    local ending = math.min(last.line, first.line + 79)
    for line = first.line, ending do excerpt[#excerpt + 1] = all_lines[line] or "" end
    return {status = "available", filename = first.filename, line = first.line,
      last_line = last.line, excerpt = table.concat(excerpt, "\n"), truncated = ending < last.line}
  end
  if info.source and (info.source:match("^@<repl%-chunk:") or info.source:match("^@<file%-chunk:")) then
    return {status = "expired", reason = "Source expired from the 128-chunk registry."}
  end
  if info.source and info.source:sub(1, 1) == "@" and not info.source:match("^@<") then
    -- Ordinary Lua require/loadfile may bypass our source capture. Report only
    -- actual Lua definition coordinates, never reread a possibly changed file.
    if info.source:match("%.lua$") then
      return {status = "location", filename = info.source:sub(2), line = info.line,
        reason = "Lua definition location; source snapshot unavailable."}
    end
  end
  return {status = "unavailable", reason = "Source unavailable for this embedded or untracked function."}
end

local function file_location(filename, line, source)
  if not source then
    local file = io.open(filename, "rb")
    if file then source = file:read(1024 * 1024); file:close() end
  end
  return {filename = filename, line = line, source_line = source and lines(source)[line]}
end

local function frame_location(frame, script)
  if not frame.source or not frame.line or internal[frame.source] then return end
  if chunks[frame.source] then return chunks[frame.source][frame.line] end
  if frame.source:sub(1, 1) == "@" and not frame.source:match("^@<") then
    local filename, line = frame.source:sub(2), frame.line
    local map = compiler.sourcemap[frame.source]
    if map and map[line] then
      filename, line = map[line][1] or filename, map[line][2]
      if filename == "unknown" then filename = frame.source:sub(2) end
    end
    if line then return file_location(filename, line, script and script.filename == filename and script.source) end
  end
end

local function frame_name(frame, state)
  if frame.name then return fennel.unmangle(frame.name) end
  if state and state.env then
    local names = {}
    for name, value in pairs(state.env.___replLocals___ or {}) do
      if value == frame["function"] and not name:match("^%*%d$") then names[#names + 1] = name end
    end
    table.sort(names)
    return names[1]
  end
end

function diagnostics.error(kind, value, state, script)
  if type(value) == "table" and forwarded[value] then return forwarded[value] end
  local raw, diagnostic = text(value), {frames = {}, notes = {}}
  local first = raw:match("^[^\n]*")
  local filename, line, column, message = first:match("^(.-):(%d+):(%d+): %a+ error: (.*)$")
  if message then
    kind = first:match(": (Parse) error:") or first:match(": (Compile) error:") or kind
    line, column = tonumber(line), tonumber(column)
    if script or filename ~= "unknown" then
      if filename == "unknown" then filename = script.filename end
      diagnostic.location = file_location(filename, line, script and script.filename == filename and script.source)
      diagnostic.location.column = column + 1
    else diagnostic.location = form_location(state and state.diagnostics.form, line, column) end
    for note in raw:gmatch("\n%* ([^\n]+)") do diagnostic.notes[#diagnostic.notes + 1] = note end
  else
    message = raw:match("^(.-)\nstack traceback:") or raw
    local cause = raw:match("\ncaused by:%s*(.*)")
    if cause then message = cause:match("^(.-)\nstack traceback:") or cause end
    local frames = diagnostics.stack()
    local prefix, body = message:match("^(.+):%d+: (.*)$")
    if prefix then
      if script and kind == "Parse" then message = body
      else
        for _, frame in ipairs(frames) do
          if frame.source == "@" .. prefix or frame.short_src == prefix then message = body; break end
        end
      end
    end
    message = message:gsub("%s+$", "")
    for _, frame in ipairs(frames) do
      local loc = frame_location(frame, script)
      if loc then
        if #diagnostic.frames < 12 then
          diagnostic.frames[#diagnostic.frames + 1] = {location = loc, name = frame_name(frame, state)}
        else diagnostic.notes[#diagnostic.notes + 1] = "Additional stack frames omitted."; break end
      end
    end
    diagnostic.location = diagnostic.frames[1] and diagnostic.frames[1].location
    -- Lua syntax errors are reported before a function can appear on the stack.
    if not diagnostic.location and script and kind == "Parse" then
      local error_line = first:match("^.*:(%d+):")
      if error_line then diagnostic.location = file_location(script.filename, tonumber(error_line), script.source) end
    end
  end
  return {kind = kind, message = message, diagnostic = diagnostic, original = value}
end

-- Preserve source/stack information across protected loader boundaries without
-- exposing an arbitrary user table as a trusted diagnostic.
function diagnostics.raise(failure)
  local token = setmetatable({}, {__tostring = function() return failure.message end})
  forwarded[token] = failure
  error(token, 0)
end

local function protect(chunk, script, ...)
  return xpcall(chunk, function(value)
    local raw = text(value)
    local kind = raw:match(": (Parse) error:") or raw:match(": (Compile) error:") or "Runtime"
    return diagnostics.error(kind, value, nil, script)
  end, ...)
end

local function load_script(source, filename, key)
  local script = {source = source, filename = filename}
  local chunk, failure = load_lua(source, key, "t", _G)
  if not chunk then
    local line, message = failure:match("^.-:(%d+): (.*)$")
    if line then failure = filename .. ":" .. line .. ": " .. message end
    local report = diagnostics.error("Parse", failure, nil, script)
    -- Required Lua syntax errors have no module frame. Keep caller frames as
    -- context, but point the primary location at the source that failed to parse.
    if line then report.diagnostic.location = file_location(filename, tonumber(line), source) end
    return nil, report
  end
  return chunk
end

function diagnostics.run_lua(source, filename, ...)
  local key = source_key("file")
  local chunk, failure = load_script(source, filename, key)
  if not chunk then return false, failure end
  local locations = {}
  for line, text in ipairs(lines(source)) do locations[line] = {filename = filename, line = line, source_line = text} end
  remember(key, locations, {[filename] = source})
  return protect(chunk, {source = source, filename = filename}, ...)
end

function diagnostics.run_fennel(source, options, ...)
  local function chunk(...) return fennel.eval(source, options, ...) end
  return protect(chunk, {source = source, filename = options.filename}, ...)
end

function diagnostics.check_lua(source, filename)
  local chunk, failure = load_script(source, filename, source_key("check"))
  return chunk ~= nil, failure
end

function diagnostics.compile_fennel(source, options)
  local script = {source = source, filename = options.filename}
  return protect(function()
    -- Match eval's strict global checking, including arg supplied by the runner.
    options.allowedGlobals = specials["current-global-names"](_G)
    options.allowedGlobals[#options.allowedGlobals + 1] = "arg"
    local code, map = fennel["compile-string"](source, options)
    -- Validate emitted Lua too (including explicit `lua` forms), never call it.
    local chunk, failure = load_lua(code, source_key("check"), "t", _G)
    if not chunk then
      local line, message = failure:match("^.-:(%d+): (.*)$")
      local position = line and map[tonumber(line)]
      local diagnostic = {frames = {}, notes = {}}
      if position and position[2] then
        local filename = position[1] == "unknown" and options.filename or position[1]
        diagnostic.location = file_location(filename, position[2], filename == options.filename and source)
      else
        diagnostic.notes[1] = "Generated Lua" .. (line and " line " .. line or "") .. "; source position unavailable."
      end
      diagnostics.raise({kind = "Compile", message = "generated Lua: " .. (message or failure), diagnostic = diagnostic})
    end
    return code
  end, script)
end

function diagnostics.check_fennel(source, options)
  local ok, result = diagnostics.compile_fennel(source, options)
  if not ok then return false, result end
  return true
end

function diagnostics.check_source(source, filename)
  local read = fennel.parser(source, filename, {["error-pinpoint"] = false})
  local ok, failure = pcall(function() while read() do end end)
  if not ok then return diagnostics.error("Parse", failure, nil, {source = source, filename = filename}) end
end

return diagnostics
