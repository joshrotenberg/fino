-- Shared runtime helpers. No terminal or provider dependencies.
local fennel = require("fennel")
local diagnostics = require("repl.diagnostics")
local repl = {}
local active
local driver_yield, running, isyieldable = coroutine.yield, coroutine.running, coroutine.isyieldable
local event_token, cancelled = {}, {}

-- The evaluator behaves like Lua's main thread: user-created child coroutines
-- may yield, while the evaluator itself must return normally to Fennel.
coroutine.yield = function(...)
  if active and running() == active.thread then
    error("cannot yield from REPL evaluation; use a child coroutine", 0)
  end
  return driver_yield(...)
end
coroutine.isyieldable = function(thread)
  if active and (thread or running()) == active.thread then return false end
  if thread then return isyieldable(thread) end
  return isyieldable()
end
local names = setmetatable({}, {__mode = "k"})
local inspectors, extensions = {}, {}
local object_types = {}
local reloading = {}

-- Rust registers descriptions once per userdata type. These predicates only
-- check Rust type identity; looking up metadata never reads application fields.
function repl._register_object_type(spec)
  for _, existing in ipairs(object_types) do
    assert(existing.name ~= spec.name, "object type name already registered: " .. spec.name)
  end
  object_types[#object_types + 1] = spec
end

local function object_type(value)
  if type(value) == "userdata" then
    for _, spec in ipairs(object_types) do
      if spec.test(value) then return spec end
    end
  end
end

local function name_of(value)
  if names[value] then return names[value] end
  if active and active.env then
    for name, candidate in pairs(active.env.___replLocals___ or {}) do
      if candidate == value and not name:match("^%*%d$") then return name end
    end
  end
  return "function"
end

-- Settings belong to this VM, not the terminal. Copies prevent accidental
-- mutation; invalid updates never leave partially changed defaults.
local render_defaults = {depth = 4, length = 8000}
local documents = setmetatable({}, {__mode = "k"})

local function render_options(opts, base)
  local result = {}
  for key, value in next, base or render_defaults do result[key] = value end
  assert(opts == nil or type(opts) == "table", "render options must be a table")
  for key, value in next, opts or {} do
    assert(key == "depth" or key == "length", "unknown render option: " .. tostring(key))
    assert((key == "length" and value == false)
      or (type(value) == "number" and value >= 1 and value < math.huge
        and value == math.floor(value) and (key ~= "depth" or value <= 128)),
      "render " .. key .. " must be " .. (key == "depth" and "an integer from 1 to 128" or "a positive integer or false"))
    result[key] = value
  end
  return result
end

local function clip(text, options)
  local length = options.length
  if length == false or #text <= length then return text end
  -- Values formatted by Fennel have escaped invalid bytes. Documents can contain
  -- arbitrary bytes; keep the fallback safe for a valid multibyte boundary too.
  local ok, boundary = pcall(utf8.offset, text, length + 1)
  if ok and not boundary then return text end
  if not ok then
    boundary = length + 1
    while boundary > 1 and (text:byte(boundary) or 0) >= 128
      and (text:byte(boundary) or 0) < 192 do boundary = boundary - 1 end
  end
  return text:sub(1, boundary - 1)
    .. "\n... <rendering truncated: length " .. length .. "; use repl.render/page with {:length false}>"
end

local function document(text, opts)
  local value = setmetatable({text = text}, {__fennelview = function(t) return t.text end})
  documents[value] = opts and render_options(opts) or false
  return value
end

local function options_for(value, opts)
  local saved = documents[value]
  return render_options(opts, saved or render_defaults)
end

local function format_value(value, options)
  -- A document is already formatted. Its outer wrapper must not consume depth.
  if documents[value] ~= nil then return value.text end
  options = {depth = options.depth}
  options.preprocess = function(candidate)
    local spec = object_type(candidate)
    if spec then
      -- A temporarily borrowed object must still be printable.
      local ok, summary = pcall(spec.summary, candidate)
      return document("#<" .. (ok and summary or spec.name .. " unavailable") .. ">")
    end
    return candidate
  end
  return fennel.view(value, options)
end

local function view(value, opts)
  local options = options_for(value, opts)
  return clip(format_value(value, options), options)
end

function repl.render_options()
  return render_options()
end

function repl.configure_render(opts)
  assert(type(opts) == "table", "configure_render expects an options table")
  render_defaults = render_options(opts)
end

function repl.render(value, opts)
  local options = options_for(value, opts)
  -- Retain the explicit options so the normal outer printer does not truncate
  -- an expanded document again. The original value/result is never replaced.
  return document(format_value(value, options), options)
end

local function member_signature(spec, name, member)
  if member.kind == "method" then
    return "(" .. spec.name .. ":" .. name
      .. (#member.args > 0 and " " .. table.concat(member.args, " ") or "") .. ")"
  end
  return spec.name .. "." .. name .. " [field]"
end

function repl.doc(value, spec)
  assert(type(value) == "function", "repl.doc expects a function")
  assert(type(spec) == "table" and type(spec.doc) == "string", "documentation needs doc text")
  fennel.metadata:setall(value, "fnl/arglist", spec.args or {}, "fnl/docstring", spec.doc)
  return value
end

function repl.help(value, member_name)
  if value == nil then
    return document([[Fino
  (h value)           documentation and signatures
  (h object :member)  Rust object's method or field documentation
  (i value opts?)     inspect a value; optional {:depth 8 :length false}
  (repl.render value opts?) format with per-call depth/length overrides
  (repl.configure_render opts) set VM defaults; (repl.render_options) reads a copy
  (s value)           definition location and retained source excerpt
  (s object :member) Rust member metadata; no getter or method execution
  (repl.search text) search loaded names/docs and Rust object descriptions
  (v n)              first value from numbered result n; (v) for latest result
  (page value opts?) page a value or document; plain output outside a terminal
  (repl.use module)  load an extension's exports, docs, and inspectors
  (repl.reload name) replace a runtime module's cache entry; old references stay old
  (repl.load_file path) run a Lua/Fennel file in its own chunk; return its values
  (repl.emit text)   enqueue a line of application output
  ,edit [last|draft] edit a fresh draft, previous input, or saved draft in VISUAL/EDITOR
  ,load [FILE.fnl]   evaluate a file in live REPL scope; defaults to .repl.fnl
  ,doc FORM          documentation for macros and special forms
  ,find NAME         raw name/path lookup of a value's source; no expression evaluation
  ,apropos PATTERN   search loaded modules
  ,reload MODULE     replace a runtime module's cache entry; rebind aliases explicitly
  ,help              all Fennel commands
  ,exit              return to the host

User init then project .repl.fnl run in the REPL scope.
Tab completes live bindings, table members, and described Rust objects.
Ctrl-R searches history.
After -i SCRIPT: workspace is its first return; script-results holds all returns + n.]])
  end
  local spec = object_type(value)
  if spec then
    if member_name ~= nil then
      local member = spec.members[member_name]
      assert(member, "unknown " .. spec.name .. " member: " .. tostring(member_name))
      return document(member_signature(spec, member_name, member) .. "\n" .. member.doc)
    end
    local lines, keys = {spec.name, spec.doc}, {}
    for name in pairs(spec.members) do keys[#keys + 1] = name end
    table.sort(keys)
    for _, name in ipairs(keys) do
      lines[#lines + 1] = "  " .. member_signature(spec, name, spec.members[name])
    end
    return document(table.concat(lines, "\n"))
  end
  assert(member_name == nil, "member help requires a described Rust object")
  if type(value) == "function" then
    return document(fennel.doc(value, name_of(value)))
  end
  return document("Type: " .. type(value) .. "\n" .. format_value(value, render_options()))
end

function repl.inspect(value, opts)
  local options = render_options(opts)
  local spec = object_type(value)
  if spec then
    return document(spec.name .. "\n" .. format_value(spec.inspect(value), options), opts)
  end
  for _, inspector in ipairs(inspectors) do
    if inspector.test(value) then
      return document(inspector.name .. "\n" .. tostring(inspector.inspect(value)), opts)
    end
  end
  local lines = {"Type: " .. type(value), "Value: " .. format_value(value, options)}
  if type(value) == "table" then
    local keys = {}
    for key in pairs(value) do keys[#keys + 1] = tostring(key) end
    table.sort(keys)
    lines[#lines + 1] = "Keys: " .. table.concat(keys, ", ")
  elseif type(value) == "function" then
    lines[#lines + 1] = fennel.doc(value, name_of(value))
  end
  return document(table.concat(lines, "\n"), opts)
end

function repl.source_info(value, member_name)
  assert(member_name == nil or type(member_name) == "string", "member name must be a string")
  local spec = object_type(value)
  if spec then
    if member_name ~= nil then
      local member = spec.members[member_name]
      assert(member, "unknown " .. spec.name .. " member: " .. tostring(member_name))
      return {status = "native", reason = "Rust member; no language source.",
        signature = member_signature(spec, member_name, member), doc = member.doc}
    end
    return {status = "native", reason = "Rust object; no language source.", signature = spec.name, doc = spec.doc}
  end
  assert(member_name == nil, "member source requires a described Rust object")
  if type(value) ~= "function" then
    return {status = "unavailable", reason = "Source lookup expects a function or a described Rust object."}
  end
  return diagnostics.definition(value)
end

function repl.source(value, member_name)
  local info = repl.source_info(value, member_name)
  local out = {}
  if info.filename and info.line then out[#out + 1] = diagnostics.display_line(info.filename) .. ":" .. info.line end
  if info.signature then out[#out + 1] = info.signature end
  if info.doc then out[#out + 1] = info.doc end
  if info.excerpt then
    local line = info.line
    for text in (info.excerpt .. "\n"):gmatch("(.-)\n") do
      out[#out + 1] = line .. " | " .. diagnostics.display_line(text)
      line = line + 1
    end
    if info.truncated then out[#out + 1] = "... source excerpt limited to 80 lines." end
  else out[#out + 1] = info.reason end
  return document(table.concat(out, "\n"))
end

-- Resolve command paths through raw tables. Described userdata end a path;
-- member lookup returns metadata rather than fetching a field or method.
local function source_path(path)
  local root, tail = path:match("^([^.:]+)(.*)$")
  if not root then return end
  local locals = active and rawget(_G, "___replLocals___") or {}
  local value = rawget(locals, root)
  if value == nil then value = rawget(_G, root) end
  while tail ~= "" do
    local separator, name, rest = tail:match("^([.:])([^.:]+)(.*)$")
    if not separator then return end
    local spec = object_type(value)
    if spec then
      if rest == "" and spec.members[name] then return value, name end
      return
    end
    if type(value) ~= "table" then return end
    value, tail = rawget(value, name), rest
  end
  return value
end

function repl.search(query)
  assert(type(query) == "string", "repl.search expects literal search text")
  local needle, rows, seen_names = query:lower(), {}, {}
  local work, limited = 0, false
  local function matches(text) return text:lower():find(needle, 1, true) ~= nil end
  local function add(name, kind, doc)
    doc = type(doc) == "string" and doc or ""
    if seen_names[name] or not (matches(name) or matches(doc)) then return end
    if #rows >= 60 then limited = true; return end
    seen_names[name] = true
    rows[#rows + 1] = {name = name, kind = kind, doc = doc:match("^[^\n]*") or ""}
  end
  local function keys(tbl)
    local out = {}
    for key in next, tbl do
      work = work + 1
      if work > 4096 then limited = true; break end
      if type(key) == "string" then out[#out + 1] = key end
    end
    table.sort(out)
    return out
  end
  local walk
  walk = function(value, name, depth, ancestors)
    if work > 4096 or #rows >= 60 then limited = true; return end
    local kind = type(value)
    if kind == "function" then
      local metadata = rawget(fennel.metadata, value)
      local doc = type(metadata) == "table" and rawget(metadata, "fnl/docstring") or ""
      add(name, "function", doc)
    elseif kind == "userdata" then
      local spec = object_type(value)
      if spec then
        add(name, "Rust " .. spec.name, spec.doc)
        for _, key in ipairs(keys(spec.members)) do
          local member = rawget(spec.members, key)
          add(name .. (member.kind == "method" and ":" or ".") .. key, "Rust " .. member.kind, member.doc)
        end
      end
    elseif kind == "table" and depth > 0 and not ancestors[value]
      and value ~= _G and value ~= package and value ~= fennel and value ~= diagnostics then
      ancestors[value] = true
      for _, key in ipairs(keys(value)) do
        local child = rawget(value, key)
        local metadata = type(child) == "function" and rawget(fennel.metadata, child)
        if value ~= repl or (type(metadata) == "table" and type(rawget(metadata, "fnl/docstring")) == "string") then
          walk(child, name .. "." .. key, depth - 1, ancestors)
        end
      end
      ancestors[value] = nil
    elseif kind == "table" and depth == 0 and not ancestors[value] then
      limited = true
    end
  end
  local locals = active and rawget(_G, "___replLocals___") or {}
  for _, name in ipairs(keys(locals)) do walk(rawget(locals, name), name, 3, {}) end
  for _, name in ipairs(keys(_G)) do
    if name ~= "___replLocals___" and rawget(locals, name) == nil then walk(rawget(_G, name), name, 3, {}) end
  end
  for _, name in ipairs(keys(package.loaded)) do
    if name ~= "_G" and name ~= "fennel" and not name:match("^fennel%.")
      and name ~= "repl" and not name:match("^repl%.") then
      walk(rawget(package.loaded, name), "module/" .. name, 3, {})
    end
  end
  for _, spec in ipairs(object_types) do
    work = work + 1
    if work > 4096 then limited = true; break end
    add(spec.name, "Rust type", spec.doc)
    for _, key in ipairs(keys(spec.members)) do
      local member = rawget(spec.members, key)
      add(spec.name .. (member.kind == "method" and ":" or ".") .. key, "Rust " .. member.kind, member.doc)
    end
  end
  table.sort(rows, function(a, b) return a.name < b.name end)
  local out = {}
  for _, row in ipairs(rows) do
    out[#out + 1] = diagnostics.display_line(row.name) .. " [" .. row.kind .. "]"
      .. (row.doc ~= "" and "\n  " .. diagnostics.display_line(row.doc) or "")
  end
  if #out == 0 then out[1] = "No loaded names/docs match " .. diagnostics.display_line(string.format("%q", query)) .. "." end
  if limited then out[#out + 1] = "Search limited to depth 3 / 60 matches / 4096 entries; some entries omitted." end
  return document(table.concat(out, "\n"))
end

function repl.value(index)
  assert(active, "result history is only available in a REPL session")
  index = index or (active.next_result - 1)
  local entry = active.results[index]
  assert(entry, "no retained result at index " .. tostring(index))
  return entry.value
end

function repl.page(value, opts)
  local in_session = active and running() == active.thread
  -- Use the ordinary printer, including Rust summaries and document views.
  local text = view(value, opts)
  if in_session then
    -- Do not yield from an evaluator callback or enter the terminal here. Flush
    -- at Fennel's next safe driver boundary, even if a later form fails.
    assert(#active.pages < 32, "too many pending page requests (maximum 32 per form)")
    active.pages[#active.pages + 1] = text
  else
    print(text)
  end
end

local function refresh_globals()
  if active and active.options then
    local allowed, seen = active.options.allowedGlobals, {}
    for _, name in ipairs(allowed) do seen[name] = true end
    for name in next, _G do
      if type(name) == "string" and not seen[name] then allowed[#allowed + 1] = name end
    end
  end
end

function repl.reload(name)
  assert(type(name) == "string" and #name > 0, "repl.reload expects a module name")
  assert(name ~= "repl" and not name:match("^repl%.")
    and name ~= "fennel" and not name:match("^fennel%."), "cannot reload interpreter support modules")
  assert(not reloading[name], "recursive reload: " .. name)
  local loaded, old = package.loaded, package.loaded[name]
  for extension_name, extension in pairs(extensions) do
    assert(extension ~= old, "cannot reload registered extension " .. extension_name
      .. ": replacement is unsupported; existing exports/docs remain installed")
  end
  reloading[name], loaded[name] = true, nil
  local ok, result = xpcall(function() return require(name) end, function(failure)
    local state = active and running() == active.thread and active or nil
    return diagnostics.error("Runtime", failure, state)
  end)
  -- Always restore the cache binding on failure, including false/missing values.
  -- Global mutations, dependency loads, I/O, and changes to old tables remain.
  reloading[name] = nil
  if not ok then loaded[name] = old end
  refresh_globals()
  if not ok then
    diagnostics.raise(result)
  end
  return result
end

function repl.load_file(path)
  assert(type(path) == "string", "repl.load_file expects a .fnl or .lua path")
  local language = path:match("%.(fnl)$") or path:match("%.(lua)$")
  assert(language, "file must have a .fnl or .lua extension")
  local file, failure = io.open(path, "rb")
  assert(file, failure)
  local source, read_error = file:read("*a")
  file:close()
  assert(source, read_error)
  local result
  if language == "lua" then
    -- Preserve the shebang's newline so file coordinates match the actual file.
    if source:sub(1, 2) == "#!" then source = source:match("\n.*") or "" end
    result = table.pack(diagnostics.run_lua(source, path))
  else
    result = table.pack(diagnostics.run_fennel(source, {
      filename = path, ["global-mangle"] = false, ["error-pinpoint"] = false, useMetadata = true,
    }))
  end
  refresh_globals()
  if not result[1] then diagnostics.raise(result[2]) end
  return table.unpack(result, 2, result.n)
end

function repl.use(extension)
  assert(type(extension) == "table", "repl.use expects an extension table")
  assert(type(extension.name) == "string", "extension needs a name")
  if extensions[extension.name] then
    assert(extensions[extension.name] == extension, "extension name already registered: " .. extension.name)
    return extension
  end
  local exports, docs = extension.exports or {}, extension.docs or {}
  assert(type(exports) == "table" and type(docs) == "table", "exports/docs must be tables")
  -- Validate the entire registration before installing any exports.
  for name in pairs(exports) do
    assert(type(name) == "string" and name:match("^[%a_][%w_-]*$"), "invalid export name")
    assert(rawget(_G, name) == nil, "export already exists: " .. name)
  end
  for name, spec in pairs(docs) do
    assert(type(exports[name]) == "function", "documentation must name an exported function")
    assert(type(spec) == "table" and type(spec.doc) == "string", "documentation needs doc text")
    assert(spec.args == nil or type(spec.args) == "table", "args must be a table")
  end
  assert(extension.inspectors == nil or type(extension.inspectors) == "table", "inspectors must be a table")
  for _, inspector in ipairs(extension.inspectors or {}) do
    assert(type(inspector) == "table", "inspector must be a table")
    assert(type(inspector.name) == "string" and type(inspector.test) == "function"
      and type(inspector.inspect) == "function", "inspector needs name, test, inspect")
  end
  for name, value in pairs(exports) do
    rawset(_G, name, value)
    if type(value) == "function" then names[value] = name end
    if docs[name] then repl.doc(value, docs[name]) end
    if active and active.options then active.options.allowedGlobals[#active.options.allowedGlobals + 1] = name end
  end
  for _, inspector in ipairs(extension.inspectors or {}) do inspectors[#inspectors + 1] = inspector end
  extensions[extension.name] = extension
  return extension
end

repl.doc(repl.help, {args = {"value?", "member?"}, doc = "Show workspace help, function documentation, or a Rust object's type/member documentation."})
repl.doc(repl.inspect, {args = {"value", "opts?"}, doc = "Inspect a value using registered inspectors. Optional {depth=1..128, length=positive integer or false} overrides VM rendering defaults; Rust snapshots are taken only here, not during completion."})
repl.doc(repl.render, {args = {"value", "opts?"}, doc = "Return a formatted document with optional depth/length overrides. Defaults: depth 4, length 8000 displayed Unicode codepoints per value/document, excluding the truncation marker. Use {depth=8, length=false} for more detail, including (repl.render (v n) ...). Fennel's {...}/[...] marks depth omissions; cycle labels are preserved. Limits affect presentation, not retained values, evaluation, or formatter traversal cost."})
repl.doc(repl.render_options, {args = {}, doc = "Return a copy of this VM's rendering defaults (depth and length). Scripts, help, inspection, results and explicit paging share them; ordinary print and diagnostics are unchanged."})
repl.doc(repl.configure_render, {args = {"opts"}, doc = "Atomically update this VM's rendering defaults. Accepts depth (integer 1..128) and length (positive integer, or false for unlimited displayed text). Omitted keys retain their setting; returns no values. Put this call in .repl.fnl for interactive preferences. Length caps formatted text, not evaluation or traversal cost."})
repl.doc(repl.source, {args = {"value", "member?"}, doc = "Show a definition location and retained source excerpt, or explain native/unavailable/expired source. Rust members use static metadata. Use ,doc FORM for macros/special forms."})
repl.doc(repl.source_info, {args = {"value", "member?"}, doc = "Return structured definition metadata: status, optional filename/line/last_line/excerpt/truncated, or a reason. Source snapshots share the bounded diagnostic registry."})
repl.doc(repl.search, {args = {"text"}, doc = "Search loaded names and docs with a literal ASCII-case-insensitive substring. Raw table traversal (depth 3), at most 4096 entries / 60 matches; includes registered Rust type/member metadata. Does not call candidate functions, getters, inspectors, or metamethods. Use ,doc FORM for macro/form documentation."})
repl.doc(repl.value, {args = {"index?"}, doc = "Retrieve a retained evaluation's first value (latest by default)."})
repl.doc(repl.page, {args = {"value", "opts?"}, doc = "Page a value using the normal printer and optional depth/length overrides; try (page (h)), (page (i value {:depth 8})), or (page (v n) {:depth 8 :length false}). Already formatted documents retain their snapshot depth. Returns no values. Scripts and piped REPLs print normally. Presentation follows the current form; evaluation effects are retained."})
repl.doc(repl.use, {args = {"extension"}, doc = "Register an extension's exports, documentation, and inspectors."})
repl.doc(repl.reload, {args = {"module-name"}, doc = "Reload a runtime module, returning its new value. Old aliases/results stay old; assign the new value explicitly. Restores only this cache binding on failure; other effects remain. Registered extensions/support modules cannot be reloaded. Dependencies and macro-module caches are unchanged."})
repl.doc(repl.load_file, {args = {"path"}, doc = "Run a .lua or .fnl file as an independent chunk in shared globals, returning all values. Does not populate package.loaded or change arg. Chunk locals/macros are private; use ,load FILE.fnl at a terminal to define tools in live REPL scope. Earlier execution effects remain on failure."})

_G.repl, _G.h, _G.i, _G.v, _G.page, _G.s = repl, repl.help, repl.inspect, repl.value, repl.page, repl.source

-- Validate syntax using the public Fennel parser. The probe never evaluates code.
function repl.incomplete(source)
  if source:match("^%s*,") then return false end
  local sent, at_eof, depth = false, false, 0
  local stream = fennel.granulate(function(state)
    if not sent then sent = true; return source .. "\n" end
    at_eof, depth = true, state["stack-size"]
    return nil
  end)
  local read = fennel.parser(stream)
  pcall(function() while read() do end end)
  -- Prefixes and strings also appear in the parser stack at end of input.
  return at_eof and depth > 0
end

function repl.new_session()
  assert(not active, "this Lua runtime already has an active REPL")
  local state = {next_result = 1, results = {}, record = true, rendered = false, errors = {}, pages = {}, event_token = event_token}
  diagnostics.session(state)
  local function flush_events()
    while #state.pages > 0 do
      driver_yield(event_token, "page", table.remove(state.pages, 1))
    end
    while #state.errors > 0 do
      driver_yield(event_token, "error", table.remove(state.errors, 1))
    end
  end
  local options = {
    ["global-mangle"] = false,
    ["error-pinpoint"] = false,
    ["view-opts"] = {depth = 4},
    filename = "<repl>",
    plugins = {{name = "workspace-commands", versions = {fennel.version},
      ["repl-command-find"] = repl.doc(function(_, read, on_values, on_error)
        local ok, has_form, form = pcall(read)
        if not ok or not has_form or not (type(form) == "string" or fennel["sym?"](form)) then
          return on_error("Repl", "Usage: ,find NAME (raw name/path lookup; expressions are not evaluated)")
        end
        local value, member = source_path(tostring(form))
        if value == nil then return on_error("Repl", "Unknown value; raw lookup does not read getters. Use ,doc FORM for macros/special forms.") end
        return on_values({view(repl.source(value, member))})
      end, {args = {"NAME"}, doc = "Show retained definition source for a raw name/path; never evaluate expressions or read getters."}),
      ["repl-command-reload"] = repl.doc(function(_, read, on_values, on_error)
        local ok, has_form, form = pcall(read)
        if not ok or not has_form then
          return on_error("Parse", "Usage: ,reload MODULE (a module name, not an expression)")
        end
        local success, failure = xpcall(function()
          repl.reload(tostring(form))
        end, function(value)
          return diagnostics.error("Runtime", value, active)
        end)
        if not success then
          if repl.interrupted() then on_error("Interrupted", "evaluation interrupted")
          else active.errors[#active.errors + 1] = failure end
        else
          on_values({"Reloaded " .. tostring(form) .. "; existing references unchanged."})
        end
      end, {args = {"MODULE"}, doc = "Reload a runtime module; old references stay old. Use require to rebind."}),
    }},
    init = function(opts)
      state.options, state.env = opts, opts.env
      state.diagnostics.constructing = false
    end,
    registerCompleter = function(fn)
      local function complete(fragment, line)
        local matches = {}
        -- The upstream completer looks up mangled local names when descending
        -- tables. Saved REPL locals use source names, including Unicode.
        local path, separator, partial = fragment:match("^(.-)([.:])([^.:]*)$")
        if path then
          local value, first = nil, true
          for part in path:gmatch("[^.]+") do
            if first then
              value = rawget(state.env.___replLocals___ or {}, part)
              if value == nil then value = rawget(_G, part) end
              first = false
            elseif type(value) == "table" then value = rawget(value, part)
            else value = nil; break end
          end
          local spec = object_type(value)
          if spec then
            for key, member in pairs(spec.members) do
              if key:sub(1, #partial) == partial
                and (separator ~= ":" or member.kind == "method") then
                matches[#matches + 1] = path .. separator .. key
              end
            end
            return matches
          elseif type(value) == "table" then
            for key, member in pairs(value) do
              if type(key) == "string" and key:sub(1, #partial) == partial
                and (separator ~= ":" or type(member) == "function") then
                matches[#matches + 1] = path .. separator .. key
              end
            end
          end
        end
        for _, match in ipairs(fn(fragment, line)) do matches[#matches + 1] = match end
        return matches
      end
      state.completer = function(...)
        -- Completion is best effort; broken user metamethods must not end a shell.
        local ok, matches = pcall(complete, ...)
        return ok and matches or {}
      end
    end,
    readChunk = function(parser_state)
      flush_events()
      local input = driver_yield(event_token, "read", parser_state["stack-size"])
      if input == false then error(cancelled, 0) end
      diagnostics.accept(state, input, parser_state["stack-size"])
      return input
    end,
    pp = function(value)
      state.rendered = true
      return view(value)
    end,
    onValues = function(values)
      flush_events()
      if state.rendered and state.record then
        local index = state.next_result
        state.results[index] = {value = state.env._}
        state.results[index - 100] = nil
        state.next_result = index + 1
      end
      state.rendered = false
      driver_yield(event_token, "values", values)
    end,
    onError = function(kind, message)
      state.rendered = false
      -- Lua error handlers cannot yield. Deliver errors at the next safe boundary.
      if message == cancelled then kind, message = "InputCancelled", "input cancelled" end
      if repl.interrupted() then kind, message = "Interrupted", "evaluation interrupted" end
      if kind == "Interrupted" or kind == "InputCancelled" then
        state.errors[#state.errors + 1] = {kind = kind, message = message}
      else
        local ok, result = pcall(diagnostics.error, kind, message, state)
        if not ok then
          local printable, fallback = pcall(tostring, message)
          result = {kind = kind, message = printable and fallback or "<unprintable error value>"}
        end
        state.errors[#state.errors + 1] = result
      end
    end,
  }
  state.runner = function()
    state.thread = running()
    state.diagnostics.constructing = true
    diagnostics.enter(state)
    fennel.repl(options)
    flush_events()
    diagnostics.leave()
    active = nil
  end
  active = state
  return state
end

return repl
