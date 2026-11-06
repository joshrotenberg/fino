local s = require("finocchio.schema")
local c = require("finocchio.schema.contract")
local Config = s.compile({"record", {closed = true}, {"host", {"string", {["min-length"] = 1}}}, {"port", {"integer", {min = 1, max = 65535}}}})
local Visitor = s.compile({"fn", {"args", "string"}, {"returns", "boolean"}})
local Visit = s.compile({"fn", {"args", Config, Visitor}, {"returns", "integer"}})
local function implementation(config, visitor)
  if visitor((config.host .. ":" .. config.port)) then
    return 1
  else
    return 0
  end
end
local visit = c.wrap(Visit, implementation, {provider = "service", caller = "application"})
local function main(scenario)
  local config = {host = "localhost", port = 8080}
  if (scenario == "config") then
    assert(rawequal(s.assert(Config, config), config))
    return print(("config=" .. config.host .. ":" .. config.port))
  elseif (scenario == "bad-config") then
    return s.assert(Config, {host = "", port = "8080", debug = true})
  elseif (scenario == "limit") then
    local Items = s.compile({"sequence", "integer"}, {["max-work"] = 100})
    local items = {}
    for i = 1, 34 do
      items[i] = i
    end
    return s.assert(Items, items)
  else
    local accepted
    local function _2_(address)
      print(("visit=" .. address))
      if (scenario == "bad-callback") then
        return "yes"
      else
        return true
      end
    end
    accepted = visit(config, _2_)
    return print(("accepted=" .. accepted))
  end
end
return main