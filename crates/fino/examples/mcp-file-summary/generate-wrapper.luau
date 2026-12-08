--!strict
-- fino: script
local mcp = require("@fino/mcp")
local io = require("@fino/io-types")

type Object = {[string]: unknown}
type Field = {key: string, luauType: string, integer: boolean}

local scalar: {[string]: string} = {
    string = "string",
    boolean = "boolean",
    number = "number",
    integer = "number",
}

local function fields(schema: Object, label: string): {Field}
    assert(schema.type == "object" and schema.additionalProperties == false, label .. ": expected a closed object")
    local properties = schema.properties
    local required = schema.required
    assert(type(properties) == "table" and type(required) == "table", label .. ": expected properties and required")

    local result: {Field} = {}
    local seen: {[string]: boolean} = {}
    for index, key in required :: {[number]: unknown} do
        assert(index == #result + 1 and type(key) == "string" and not seen[key], label .. ": invalid required field list")
        local prop = (properties :: Object)[key]
        assert(type(prop) == "table", label .. ": missing schema for " .. key)
        local kind = (prop :: Object).type
        assert(type(kind) == "string", label .. ": expected a scalar type for " .. key)
        local luauType = scalar[kind]
        assert(luauType, label .. ": unsupported type " .. kind .. " for " .. key)
        seen[key] = true
        table.insert(result, {key = key, luauType = luauType, integer = kind == "integer"})
    end
    for key in properties :: Object do
        assert(type(key) == "string" and seen[key], label .. ": every property must be required")
    end
    table.sort(result, function(a: Field, b: Field): boolean
        return a.key < b.key
    end)
    return result
end

local function recordType(record: {Field}): string
    local entries = {}
    for _, field in record do
        table.insert(entries, string.format("[%q]: %s", field.key, field.luauType))
    end
    return "{ " .. table.concat(entries, ", ") .. " }"
end

local function generate(tool: mcp.Tool): string
    local input = fields(tool.inputSchema, "input schema")
    local output = fields(assert(tool.outputSchema, "tool has no output schema"), "output schema")
    local arguments = {}
    for _, field in input do
        table.insert(arguments, string.format("[%q] = args[%q]", field.key, field.key))
    end
    local lines = {
        "--!strict",
        "-- Generated from MCP tools/list by generate-wrapper.luau.",
        'local mcp = require("@fino/mcp")',
        "",
        "export type Args = " .. recordType(input),
        "export type Output = " .. recordType(output),
        "",
        "local function call(client: mcp.Client, args: Args): Output",
        string.format("    local reply = client.call_tool(%q, { %s })", tool.name, table.concat(arguments, ", ")),
        "    if reply.isError then",
        '        local first = if type(reply.content) == "table" then reply.content[1] else nil',
        '        error(if type(first) == "table" and type(first.text) == "string" then first.text else "MCP tool call failed", 2)',
        "    end",
        "    local row = reply.structuredContent",
        '    assert(type(row) == "table", "expected MCP structuredContent object")',
    }
    for _, field in output do
        local access = string.format("row[%q]", field.key)
        local check = string.format("type(%s) == %q", access, field.luauType)
        if field.integer then
            check ..= string.format(" and %s %% 1 == 0", access)
        end
        table.insert(lines, string.format("    assert(%s, %q)", check, "unexpected result field: " .. field.key))
    end
    table.insert(lines, "    return row :: Output")
    table.insert(lines, "end")
    table.insert(lines, "")
    table.insert(lines, "return {call = call}")
    return table.concat(lines, "\n")
end

local function main(ctx: mcp.Context & io.OutputContext, argv: mcp.Args)
    assert(#argv >= 2, "expected TOOL_NAME COMMAND [ARG ...]")
    local name = argv[1]
    local options = {command = argv[2], args = table.move(argv, 3, #argv, 1, {})}
    local source = mcp.with_stdio(ctx, options, function(client: mcp.Client): string
        for _, tool in client.list_tools() do
            if tool.name == name then
                return generate(tool)
            end
        end
        error("tool not found: " .. name)
    end)
    ctx.io["write-line"](source)
end

return main(...)
