-- Script-local lookup for pinned Fennel 1.6.1. Searchers leave the ordinary
-- path strings alone, including literal ; and ? characters in script roots.
local fennel = require("fennel")
local utils = require("fennel.utils")
local specials = require("fennel.specials")
local diagnostics = require("repl.diagnostics")
local modules = {}
-- The runtime admits one evaluator operation at a time. A VM-local scope also
-- covers child coroutines resumed by the script, without retaining roots later.
local active_root
local project_roots, project_macro_roots = {}, {}
local separator = package.config:sub(1, 1)

local function find(name, macro)
  local roots = {}
  if active_root then roots[#roots + 1] = active_root end
  for _, root in ipairs(macro and project_macro_roots or project_roots) do roots[#roots + 1] = root end
  if #roots == 0 then return end
  local relative = name:gsub("%.", separator)
  local candidates = macro
    and {{".fnlm", "fennel"}, {separator .. "init.fnlm", "fennel"},
         {".fnl", "fennel"}, {separator .. "init-macros.fnl", "fennel"},
         {separator .. "init.fnl", "fennel"},
         {".lua", "lua"}, {separator .. "init.lua", "lua"}}
    or {{".lua", "lua"}, {separator .. "init.lua", "lua"},
        {".fnl", "fennel"}, {separator .. "init.fnl", "fennel"}}
  local tried = {}
  for index, root in ipairs(roots) do
    local base = root:sub(-1) == separator and root or root .. separator
    for _, candidate in ipairs(candidates) do
      local filename = base .. relative .. candidate[1]
      local file = io.open(filename, "rb")
      if file then
        file:close()
        return filename, candidate[2]
      end
      local kind = active_root and index == 1 and "script-local" or "project"
      tried[#tried + 1] = "\n\tno " .. kind .. " file '" .. filename .. "'"
    end
  end
  return nil, nil, table.concat(tried)
end

function modules.configure_roots(paths, macro_paths)
  project_roots, project_macro_roots = {}, {}
  for i, path in ipairs(paths) do project_roots[i] = path end
  for i, path in ipairs(macro_paths) do project_macro_roots[i] = path end
end

local function options(name, macro)
  local opts = {}
  -- Mirror the pinned built-in searcher's compiler option inheritance, while
  -- retaining runtime function documentation and the observed dofile adapter.
  for key, value in pairs(utils.root.options or {}) do opts[key] = value end
  opts["module-name"], opts.useMetadata = name, true
  if macro then
    opts.env, opts.requireAsInclude, opts.allowedGlobals = "_COMPILER", false, nil
  end
  return opts
end

local function lua_source(filename)
  local file = assert(io.open(filename, "rb"))
  local source, failure = file:read("*a")
  file:close()
  assert(source, failure)
  if source:sub(1, 2) == "#!" then source = source:match("\n.*") or "" end
  return source
end

local function searcher(name)
  local filename, language, tried = find(name)
  if not filename then return tried end
  if language == "fennel" then
    local opts = options(name)
    return function(...) return fennel.dofile(filename, opts, ...) end, filename
  end
  return function(...)
    local result = table.pack(diagnostics.run_lua(lua_source(filename), filename, ...))
    if not result[1] then diagnostics.raise(result[2]) end
    return table.unpack(result, 2, result.n)
  end, filename
end

local function macro_searcher(name)
  local filename, language = find(name, true)
  if not filename then return end
  if language == "fennel" then
    local opts = options(name, true)
    return function(...) return fennel.dofile(filename, opts, ...) end, filename
  end
  -- Match the pinned Lua macro searcher: execute Lua in the compiler environment,
  -- not the application's globals. No native modules or full debug are exposed.
  return specials["load-code"](lua_source(filename), specials["make-compiler-env"](),
    "@" .. filename), filename
end

-- require already checks package.loaded, then the preload searcher at slot 1.
-- Missing local candidates fall through to the original host paths/searchers.
table.insert(package.searchers, 2, searcher)
table.insert(fennel["macro-searchers"], 1, macro_searcher)

local function scoped(root, fn, ...)
  local previous = active_root
  local guard <close> = setmetatable({}, {__close = function() active_root = previous end})
  active_root = root
  return fn(...)
end

function modules.run_lua(root, source, name, ...)
  return scoped(root, diagnostics.run_lua, source, name, ...)
end

function modules.run_fennel(root, source, opts, ...)
  return scoped(root, diagnostics.run_fennel, source, opts, ...)
end

function modules.check_fennel(root, source, opts)
  return scoped(root, diagnostics.check_fennel, source, opts)
end

function modules.compile_fennel(root, source, opts)
  return scoped(root, diagnostics.compile_fennel, source, opts)
end

function modules.run_task(module_name, export_name, args, label)
  return scoped(nil, diagnostics.run_lua, [[
local module_name, export_name, args = ...
local exports = require(module_name)
assert(type(exports) == 'table', 'task module must return a table: ' .. module_name)
local task = rawget(exports, export_name)
assert(type(task) == 'function', 'task export must be a function: ' .. module_name .. '.' .. export_name)
return task(table.unpack(args, 1, args.n))
]], label, module_name, export_name, args)
end

function modules.run_function(task, args, label)
  return scoped(nil, diagnostics.run_lua, [[
local task, args = ...
return task(table.unpack(args, 1, args.n))
]], label, task, args)
end

return modules
