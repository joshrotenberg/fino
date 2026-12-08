--!strict
local io = require("@fino/io-types")
local mcp = require("@fino/mcp")

export type Context = mcp.Context & io.OutputContext
return {}
