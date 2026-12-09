--!strict
-- fino: script
local mcp = require("@fino/mcp")
local io = require("@fino/io-types")

type Object = {[string]: unknown}
type Property = {key: string, schema: Object, required: boolean}

local scalar: {[string]: string} = {
    string = "string",
    boolean = "boolean",
    number = "number",
    integer = "number",
}

local function properties(schema: Object, label: string): {Property}
    assert(schema.type == "object" and schema.additionalProperties == false, label .. ": expected a closed object")
    local declared = schema.properties
    local required = schema.required
    assert(type(declared) == "table", label .. ": expected properties")
    assert(required == nil or type(required) == "table", label .. ": expected a required field list")

    local seen: {[string]: boolean} = {}
    local count = 0
    for index, key in (required or {}) :: {[number]: unknown} do
        assert(index == count + 1 and type(key) == "string" and not seen[key], label .. ": invalid required field list")
        assert((declared :: Object)[key] ~= nil, label .. ": missing schema for " .. key)
        seen[key] = true
        count += 1
    end
    local result: {Property} = {}
    for key, property in declared :: Object do
        assert(type(key) == "string" and type(property) == "table", label .. ": expected named property schemas")
        table.insert(result, {key = key, schema = property :: Object, required = seen[key] == true})
    end
    table.sort(result, function(a: Property, b: Property): boolean
        return a.key < b.key
    end)
    return result
end

local function scalarType(kind: unknown, label: string): string
    assert(type(kind) == "string", label .. ": expected a scalar type")
    return assert(scalar[kind], label .. ": unsupported scalar type " .. kind)
end

local function inputScalar(schema: Object, kind: unknown, label: string): string
    local luauType = scalarType(kind, label)
    local enum = schema.enum
    if enum == nil then
        return luauType
    end
    assert(kind == "string" and type(enum) == "table", label .. ": expected a string enum")
    local choices = {}
    for index, value in enum :: {[number]: unknown} do
        assert(index == #choices + 1 and type(value) == "string", label .. ": expected string enum values")
        table.insert(choices, string.format("%q", value))
    end
    assert(#choices > 0, label .. ": expected at least one enum value")
    table.sort(choices)
    return "(" .. table.concat(choices, " | ") .. ")"
end

local function inputKind(prop: Property, label: string): unknown
    local kind = prop.schema.type
    if type(kind) == "table" then
        local union = kind :: {unknown}
        assert(not prop.required and #union == 2 and (union[1] == "null" or union[2] == "null"),
            label .. ": expected an optional nullable type")
        return if union[1] == "null" then union[2] else union[1]
    end
    return kind
end

local function appendRecord(lines: {string}, name: string, fields: {string})
    table.insert(lines, "export type " .. name .. " = {")
    for _, field in fields do
        table.insert(lines, "    " .. field .. ",")
    end
    table.insert(lines, "}")
end

local function requireShape(
    checks: {string}, indent: string, condition: string, label: string
)
    table.insert(checks, string.format("%sassert(%s, %q)", indent, condition, "unexpected result field: " .. label))
end

local function outputValue(
    schema: Object, access: string, label: string, indent: string, checks: {string}, depth: number
): string
    assert(depth <= 24, "output schema nesting exceeds 24")
    local kind = schema.type
    if kind == "array" then
        local items = schema.items
        assert(type(items) == "table", label .. ": expected array items schema")
        requireShape(checks, indent, string.format("type(%s) == %q and json.is_array(%s)", access, "table", access), label)
        local item = "item" .. tostring(depth)
        local array = "array" .. tostring(depth)
        table.insert(checks, string.format("%slocal %s = %s :: {[number]: unknown}", indent, array, access))
        table.insert(checks, string.format("%sfor _, %s in %s do", indent, item, array))
        local itemType = outputValue(items :: Object, item, label .. "[]", indent .. "    ", checks, depth + 1)
        table.insert(checks, indent .. "end")
        return "{" .. itemType .. "}"
    elseif kind == "object" then
        requireShape(checks, indent, string.format("type(%s) == %q and not json.is_array(%s)", access, "table", access), label)
        local object = "object" .. tostring(depth)
        table.insert(checks, string.format("%slocal %s = %s :: {[string]: unknown}", indent, object, access))
        table.insert(checks, string.format("%sfor key in %s do", indent, object))
        requireShape(checks, indent .. "    ", 'type(key) == "string"', label)
        table.insert(checks, indent .. "end")
        local fields = {}
        for _, prop in properties(schema, label) do
            local field = string.format("%s[%q]", object, prop.key)
            local fieldLabel = label .. "." .. prop.key
            local fieldIndent = indent
            if not prop.required then
                table.insert(checks, string.format("%sif %s ~= nil then", indent, field))
                fieldIndent ..= "    "
            end
            local fieldType = outputValue(prop.schema, field, fieldLabel, fieldIndent, checks, depth + 1)
            if not prop.required then
                table.insert(checks, indent .. "end")
            end
            table.insert(fields, string.format("[%q]: %s%s", prop.key, fieldType, if prop.required then "" else "?"))
        end
        return "{" .. table.concat(fields, ", ") .. "}"
    end
    local luauType = scalarType(kind, "output field " .. label)
    local check = string.format("type(%s) == %q", access, luauType)
    if kind == "integer" then
        check ..= string.format(" and %s %% 1 == 0", access)
    end
    requireShape(checks, indent, check, label)
    return luauType
end

local function generate(tool: mcp.Tool): string
    local inputs = {}
    local arguments = {}
    local needsJson = false
    for _, prop in properties(tool.inputSchema, "input schema") do
        local label = "input field " .. prop.key
        local kind = inputKind(prop, label)
        local access = string.format("args[%q]", prop.key)
        local luauType
        if kind == "array" then
            local items = prop.schema.items
            assert(type(items) == "table", label .. ": expected array items schema")
            luauType = "{" .. inputScalar(items :: Object, (items :: Object).type, label .. " items") .. "}"
            needsJson = true
            local array = "json.array(" .. access .. ")"
            access = if prop.required then array else "if " .. access .. " == nil then nil else " .. array
        else
            luauType = inputScalar(prop.schema, kind, label)
        end
        table.insert(inputs, string.format("[%q]: %s%s", prop.key, luauType, if prop.required then "" else "?"))
        table.insert(arguments, string.format("        [%q] = %s,", prop.key, access))
    end

    local lines = {
        "--!strict",
        "-- Generated from MCP tools/list by generate-wrapper.luau.",
        'local mcp = require("@fino/mcp")',
    }
    table.insert(lines, "")
    appendRecord(lines, "Args", inputs)
    local checks = {}
    if tool.outputSchema then
        local outputs = {}
        for _, prop in properties(tool.outputSchema, "output schema") do
            needsJson = needsJson or prop.schema.type == "array" or prop.schema.type == "object"
            local access = string.format("row[%q]", prop.key)
            local indent = "    "
            if not prop.required then
                table.insert(checks, "    if " .. access .. " ~= nil then")
                indent ..= "    "
            end
            local luauType = outputValue(prop.schema, access, prop.key, indent, checks, 1)
            if not prop.required then
                table.insert(checks, "    end")
            end
            table.insert(outputs, string.format("[%q]: %s%s", prop.key, luauType, if prop.required then "" else "?"))
        end
        appendRecord(lines, "Output", outputs)
    else
        needsJson = true
        table.insert(lines, "-- This tool does not publish an output schema.")
        table.insert(lines, "export type Output = {[string]: unknown}")
        table.insert(checks, '    assert(not json.is_array(row), "expected MCP structuredContent object")')
        table.insert(checks, '    for key in row do assert(type(key) == "string", "expected MCP structuredContent object") end')
    end
    if needsJson then
        table.insert(lines, 4, 'local json = require("@fino/json")')
    end

    table.insert(lines, "")
    table.insert(lines, "local function call(client: mcp.Client, args: Args): Output")
    table.insert(lines, string.format("    local reply = client.call_tool(%q, {", tool.name))
    for _, argument in arguments do
        table.insert(lines, argument)
    end
    table.insert(lines, "    })")
    table.insert(lines, "    if reply.isError then")
    table.insert(lines, '        local first = if type(reply.content) == "table" then reply.content[1] else nil')
    table.insert(lines, '        error(if type(first) == "table" and type(first.text) == "string" then first.text else "MCP tool call failed", 2)')
    table.insert(lines, "    end")
    table.insert(lines, "    local row = reply.structuredContent")
    table.insert(lines, '    assert(type(row) == "table", "expected MCP structuredContent object")')
    for _, check in checks do
        table.insert(lines, check)
    end
    table.insert(lines, "    return row :: Output")
    table.insert(lines, "end")
    table.insert(lines, "")
    table.insert(lines, "return {call = call}")
    return table.concat(lines, "\n")
end

local function main(ctx: mcp.Context & mcp.HttpContext & io.OutputContext, argv: mcp.Args)
    assert(#argv >= 2, "expected TOOL_NAME COMMAND [ARG ...] or TOOL_NAME --http ENDPOINT")
    local name = argv[1]
    local function discover(client: mcp.Client): string
        for _, tool in client.list_tools() do
            if tool.name == name then
                return generate(tool)
            end
        end
        error("tool not found: " .. name)
    end
    local source
    if argv[2] == "--http" then
        assert(#argv == 3, "expected TOOL_NAME --http ENDPOINT")
        source = mcp.with_http(ctx, argv[3], discover)
    else
        local options = {command = argv[2], args = table.move(argv, 3, #argv, 1, {})}
        source = mcp.with_stdio(ctx, options, discover)
    end
    ctx.io["write-line"](source)
end

return main(...)
