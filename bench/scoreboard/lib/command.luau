--!strict
-- What the three commands here share: options (`--name value`, `--name=value`
-- and flags), a generated `--help`, and the exit status.
local io = require("@fino/io")
local system = require("./system")

export type Kind = "flag" | "text" | "label" | "list" | "integer" | "integers" | "number"
export type Option = {
    name: string, -- without the dashes
    kind: Kind,
    value: string?, -- what the help calls the value
    help: string?,
    many: boolean?, -- may be repeated; the values are a list
    required: boolean?,
}
export type Parsed = {
    values: {[string]: any}, -- by name, with `_` for `-`
    operands: {string},
}

local function key_of(name: string): string
    return (name:gsub("-", "_"))
end

local function comma_separated(value: string): {string}
    return value:split(",")
end

export type Labelled = {label: string, path: string}

local function convert(option: Option, value: string): any
    if option.kind == "text" then
        return value
    elseif option.kind == "label" then
        local label, path = value:match("^([%w._-]+)=(.*)$")
        if label == nil then
            error(`--{option.name} wants LABEL=PATH with a label of letters, digits, '.', '_' or '-': "{value}"`, 0)
        end
        return {label = label, path = path}
    elseif option.kind == "list" then
        return comma_separated(value)
    end
    local numbers: {number} = {}
    for _, part in if option.kind == "integers" then comma_separated(value) else {value} do
        local number = tonumber(part)
        if number == nil or not part:find("^%s*[-+.%d]") or (option.kind ~= "number" and number % 1 ~= 0) then
            local wanted = if option.kind == "number" then "a number" else "a whole number"
            error(`--{option.name} wants {wanted}, not "{part}"`, 0)
        end
        table.insert(numbers, number)
    end
    return if option.kind == "integers" then numbers else numbers[1]
end

-- Parse the arguments. Raises a message for the user when they are wrong.
local function parse(options: {Option}, argv: {string}, operands: number): Parsed
    local by_name: {[string]: Option} = {}
    for _, option in options do
        by_name[option.name] = option
    end
    local parsed: Parsed = {values = {}, operands = {}}
    local at = 1
    while at <= #argv do
        local argument = argv[at]
        at += 1
        local name, inline = argument:match("^%-%-([^=]+)=?(.*)$")
        if name == nil then
            if argument:sub(1, 1) == "-" and #argument > 1 then
                error(`unknown option {argument}`, 0)
            end
            table.insert(parsed.operands, argument)
            continue
        end
        local option = by_name[name]
        if option == nil then
            error(`unknown option --{name}`, 0)
        end
        local has_inline = argument:find("=", 1, true) ~= nil
        local key = key_of(name)
        if option.kind == "flag" then
            if has_inline then
                error(`--{name} takes no value`, 0)
            end
            parsed.values[key] = true
            continue
        end
        local value = inline
        if not has_inline then
            value = argv[at]
            at += 1
            if value == nil or value:find("^%-%-") then
                error(`--{name} needs a value`, 0)
            end
        end
        local converted = convert(option, value :: string)
        if option.many then
            parsed.values[key] = parsed.values[key] or {}
            for _, earlier in parsed.values[key] do
                if option.kind == "label" and earlier.label == converted.label then
                    error(`--{name} labels must be distinct`, 0)
                end
            end
            table.insert(parsed.values[key], converted)
        else
            parsed.values[key] = converted
        end
    end
    for _, option in options do
        if option.required and parsed.values[key_of(option.name)] == nil then
            error(`--{option.name} is required`, 0)
        end
    end
    if #parsed.operands ~= operands then
        error(if #parsed.operands > operands then `unexpected argument {parsed.operands[operands + 1]}`
            else "an argument is missing", 0)
    end
    return parsed
end

local function help(usage: string, about: string, options: {Option}): string
    local lines = {`usage: {usage}`, "", about, "", "options:"}
    for _, option in options do
        local head = `  --{option.name}{if option.kind == "flag" then "" else ` {option.value or "N"}`}`
        local column = 30
        if option.help == nil then
            table.insert(lines, head)
        elseif #head < column - 1 then
            table.insert(lines, head .. (" "):rep(column - #head) .. option.help)
        else
            table.insert(lines, head)
            table.insert(lines, (" "):rep(column) .. option.help)
        end
    end
    return table.concat(lines, "\n")
end

export type Command = {
    usage: string,
    about: string,
    options: {Option},
    operands: number,
    run: (system.Context, Parsed) -> number,
}

-- Run a command and return its status: 0 when all is well, 1 when the run
-- shows a problem, 2 when the arguments or the files it reads are not usable.
local function status_of(command: Command, ctx: system.Context, argv: {string}): number
    if table.find(argv, "--help") or table.find(argv, "-h") then
        io.write_line(ctx, help(command.usage, command.about, command.options))
        return 0
    end
    local ok, parsed = pcall(parse, command.options, argv, command.operands)
    if not ok then
        io.write_error_line(ctx, `usage: {command.usage}\nerror: {parsed}`)
        return 2
    end
    return command.run(ctx, parsed :: Parsed)
end

-- The `main` of a command. A script has one way to exit non-zero, and that is
-- to raise an error: Fino then exits 1, whatever the error says. So a status
-- of 2 also ends as 1, and the message is where the two differ.
local function main_of(command: Command): (system.Context, {string}) -> ()
    return function(ctx, argv)
        local status = status_of(command, ctx, argv)
        if status ~= 0 then
            error(`exit status {status}`, 0)
        end
    end
end

return {parse = parse, help = help, status_of = status_of, main_of = main_of}
