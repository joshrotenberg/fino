--!strict
-- fino: script
local mcp = require("@fino/mcp")

type Object = {[string]: unknown}
type Field = {key: string, valueType: string}
local scalar: {[string]: string} = {string = "string", boolean = "boolean", number = "number", integer = "number"}

-- The playground tools publish closed, flat records with required scalar fields.
local function fields(schema: Object): {Field}
    assert(schema.type == "object" and schema.additionalProperties == false, "expected a closed object schema")
    assert(type(schema.properties) == "table" and type(schema.required) == "table", "expected properties and required")
    local properties = schema.properties :: {[string]: Object}
    local required = schema.required :: {string}
    local keys = table.clone(required)
    table.sort(keys)
    local result: {Field} = {}
    for index, key in keys do
        assert(index == 1 or keys[index - 1] ~= key, "duplicate required field")
        local prop = assert(properties[key], "required field has no schema")
        local kind = prop.type
        assert(type(kind) == "string", "expected a scalar field type")
        table.insert(result, {key = key, valueType = assert(scalar[kind], "unsupported field type: " .. kind)})
    end
    for key in properties do
        assert(table.find(keys, key), "unsupported optional field: " .. key)
    end
    return result
end

local function recordType(record: {Field}): string
    local entries = {}
    for _, field in record do
        table.insert(entries, string.format("[%q]: %s", field.key, field.valueType))
    end
    return "{ " .. table.concat(entries, ", ") .. " }"
end

local function generate(tool: mcp.Tool): string
    local input = fields(tool.inputSchema)
    local output = fields(assert(tool.outputSchema, "expected an output schema"))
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
        "        local first = reply.content[1]",
        '        error(if first and type(first.text) == "string" then first.text else "MCP tool call failed", 2)',
        "    end",
        '    local row = assert(reply.structuredContent, "missing MCP structuredContent")',
    }
    for _, field in output do
        table.insert(lines, string.format("    assert(type(row[%q]) == %q, %q)", field.key, field.valueType, "unexpected result field: " .. field.key))
    end
    table.insert(lines, "    return row :: Output\nend\n")
    table.insert(lines, "return {")
    table.insert(lines, "    call = call,")
    table.insert(lines, string.format("    description = %q,", tool.description or tool.name))
    table.insert(lines, string.format("    argsType = %q,", recordType(input)))
    table.insert(lines, string.format("    outputType = %q,", recordType(output)))
    table.insert(lines, "}")
    return table.concat(lines, "\n")
end

local function main(ctx: mcp.Context, argv: mcp.Args): string
    assert(#argv == 3, "expected RUNNER DIRECTORY TOOL")
    local options = {command = argv[1], args = {"mcp", "serve", "--root", argv[2]}}
    return mcp.with_stdio(ctx, options, function(client: mcp.Client): string
        for _, tool in client.list_tools() do
            if tool.name == argv[3] then
                return generate(tool)
            end
        end
        error("tool not found: " .. argv[3])
    end)
end

return main(...)
