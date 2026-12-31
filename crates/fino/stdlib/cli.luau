--!strict
local check = require("@fino/context-check").check
local env = require("@fino/env")
local envTypes = require("@fino/env-types")
local io = require("@fino/io")
local ioTypes = require("@fino/io-types")
local process = require("@fino/process")

-- The type functions below run in the type checker only. They work out what `parse` returns, and
-- report a mistake as a string that starts with "\1", which `fino check` shows as an error at the
-- call that has it in its result. Calling `error` there would make the types unusable, so that one
-- mistake gives many messages, and Luau does not always show what is printed there.

-- What `parse` returns for a parameter is `value`. `presence` says what happens when it is not
-- given, or what is wrong with the settings. Both fields exist for the checker only.
export type Param<T, P> = {read value: T, read presence: P}

-- Checks the settings of a parameter that gives `value`, and says what happens when the parameter
-- is not given: "required", "default", "optional", or "unset" when no setting says so. It is
-- "unsure" for a setting that can be nil, such as `default = env.get(ctx, "EDITOR")`.
export type function Presence(settings: any, value: any)
    -- An intersection has the settings of all its tables.
    local tables: {any} = if settings:is("intersection") then settings:components() else {settings}
    local presence = "unset"
    if settings:is("union") then
        -- Only look for a setting that lets the value be missing.
        tables = {}
        for _, arm in settings:components() :: {any} do
            local properties: {[any]: any} = if arm:is("table") then arm:properties() else {}
            for key in properties do
                if key:value() == "default" or key:value() == "optional" then
                    presence = "unsure"
                end
            end
        end
    end
    local kinds: {[string]: string} = {
        env = "string", help = "string", placeholder = "string", short = "string",
        optional = "boolean", required = "boolean",
    }
    local known = {string = true, number = true, boolean = true, table = true, ["function"] = true, ["nil"] = true}
    -- The kinds of value that a type can have, or nil when that is not known, as for `any`.
    local function kindsOf(given: any): {[string]: boolean}?
        if given:is("union") then
            local all: {[string]: boolean} = {}
            for _, component in given:components() do
                local some = kindsOf(component)
                if some == nil then
                    return nil
                end
                for kind in some do
                    all[kind] = true
                end
            end
            return all
        elseif given:is("singleton") then
            return {[type(given:value())] = true}
        end
        return if known[given.tag] then {[given.tag] = true} else nil
    end
    -- Whether every value of type `given`, apart from nil, is of one of the kinds.
    local function fits(given: any, accepted: {[string]: boolean}?): boolean
        local possible = kindsOf(given)
        if accepted == nil or possible == nil then
            return true
        end
        for kind in possible do
            if kind ~= "nil" and not accepted[kind] then
                return false
            end
        end
        return true
    end
    local found: {[string]: boolean} = {}
    local missing: {[string]: boolean} = {}
    local problems: {string} = {}
    local written: {[string]: any} = {}
    for _, some in tables do
        local properties: {[any]: any} = if some:is("table") then some:properties() else {}
        for key, property in properties do
            written[key:value() :: string] = property.read
        end
    end
    for name, given in written do
        if name == "default" then
            found.default = true
            local accepted = kindsOf(value)
            if not fits(given, accepted) then
                local texts: {string} = {}
                for kind in accepted :: any do
                    if kind ~= "nil" then
                        table.insert(texts, "a " .. kind)
                    end
                end
                table.sort(texts)
                table.insert(problems, `Setting 'default' must be {table.concat(texts, " or ")}.`)
            end
        elseif kinds[name] == nil then
            table.insert(problems, `Unknown setting '{name}'. Accepted settings: default, env, help, optional, placeholder, required, short.`)
        else
            found[name] = true
            if not fits(given, {[kinds[name]] = true}) then
                table.insert(problems, `Setting '{name}' must be {if kinds[name] == "boolean" then "true" else "a string"}.`)
            end
        end
        local possible = kindsOf(given)
        if possible and possible["nil"] then
            missing[name] = true
        end
    end
    for _, name in {"required", "default", "optional"} do
        if found[name] then
            -- Two that can be nil can take turns.
            if presence ~= "unset" and not (missing[presence] and missing[name]) then
                table.insert(problems, `Settings '{presence}' and '{name}' exclude each other.`)
            end
            presence = name
        end
    end
    if missing[presence] then
        presence = if presence == "required" then "unset" else "unsure"
    end
    -- The checker gives the fields in no fixed order.
    table.sort(problems)
    return types.singleton(if #problems == 0 then presence else "\1" .. table.concat(problems, "\1"))
end

-- Checks the settings of a flag. A flag that is not given is false, so it always has a value.
export type function FlagPresence(settings)
    local problems: {string} = {}
    local tables: {any} = if settings:is("intersection") then settings:components() else {settings}
    for _, some in tables do
        local properties: {[any]: any} = if some:is("table") then some:properties() else {}
        for key, property in properties do
            local name = key:value()
            local given = property.read :: any
            if name ~= "help" and name ~= "short" then
                table.insert(problems, `Unknown setting '{name}'. A flag accepts help and short.`)
            elseif given:is("number") or given:is("boolean") or given:is("table") then
                table.insert(problems, `Setting '{name}' must be a string.`)
            end
        end
    end
    table.sort(problems)
    return types.singleton(if #problems == 0 then "flag" else "\1" .. table.concat(problems, "\1"))
end

-- The type that a parameter gives, so that a list can take a whole parameter. Taken apart by the
-- checker, its presence would only be a string.
export type function ValueOf(item)
    local value = if item:is("table") then item:readproperty(types.singleton("value")) else nil
    return value or types.any
end

-- A list that is not given is empty, so it always has a value.
export type function ListPresence(item)
    if item:is("any") or item:is("unknown") or item:is("union") then
        return types.singleton("list")
    end
    local presence = if item:is("table") then item:readproperty(types.singleton("presence")) else nil
    if presence == nil then
        return types.singleton("\1A list takes one value, such as cli.string({}).")
    end
    local given = if presence:is("singleton") then presence:value() else "unset"
    if given == "flag" or given == "list" then
        return types.singleton(`\1A list takes one value, such as cli.string(\{}), not a {given}.`)
    elseif given == "default" or given == "optional" then
        return types.singleton(`\1A list takes no '{given}' setting: without a value it is empty.`)
    end
    return types.singleton("list")
end

-- Checks the settings and the choices, which are a table from each name to its help text.
export type function ChoicePresence(choices, settings)
    if choices:is("table") then
        local index = choices:indexer()
        if (index ~= nil and index.index:is("number")) or (index == nil and next(choices:properties()) == nil) then
            return types.singleton("\1A choice takes names with help texts, as in {json = \"One object per line\"}.")
        end
    end
    return Presence(settings, types.string)
end

-- The names of the choices, as a union of strings.
export type function Keys(choices)
    local names: any = nil
    if choices:is("table") and choices:indexer() == nil then
        for name in choices:properties() do
            names = if names == nil then name else types.unionof(names, name)
        end
    end
    return if names == nil then types.string else names
end

-- The values that a command line described by `spec` gives.
export type function Args(spec)
    local problems: {string} = {}
    -- Whether the names in a section or a value are not all known here.
    local function isOpen(given: any): boolean
        if given:is("union") then
            for _, component in given:components() do
                if component:is("table") or isOpen(component) then
                    return true
                end
            end
        end
        return given:is("any") or given:is("unknown") or given:is("intersection")
    end
    local function build(command: any, top: boolean): any
        if not command:is("table") then
            return types.any
        end
        local result = types.newtable()
        local open = false
        local seen: {[string]: boolean} = {}
        local function field(name: any, value: any)
            local text = name:value()
            if seen[text] then
                table.insert(problems, `'{text}' is declared twice.`)
            elseif text == "help" then
                table.insert(problems, "'help' cannot be declared, because --help prints it.")
            end
            seen[text] = true
            result:setproperty(name, value)
        end
        for key, property in command:properties() do
            local section = key:value()
            local given = property.read :: any
            if section == "about" or (top and (section == "name" or section == "version")) then
                if given:is("number") or given:is("boolean") or given:is("table") or given:is("function") then
                    table.insert(problems, `'{section}' must be a string.`)
                end
            elseif section ~= "arguments" and section ~= "options" and section ~= "commands" then
                table.insert(problems, `Unknown field '{section}'. Accepted fields: about, arguments, commands, options{if top then ", name, version" else ""}.`)
            elseif isOpen(given) then
                -- The result accepts any name.
                open = true
            elseif not given:is("table") then
                table.insert(problems, `'{section}' must be a table.`)
            elseif given:indexer() then
                if given:indexer().index:is("number") then
                    table.insert(problems, `'{section}' must be a table from names to values, as in \{file = cli.string(\{})}.`)
                end
                -- A loop can fill a table with any name.
                open = true
            elseif section == "commands" then
                local arms: any = nil
                for name, entry in given:properties() do
                    local arm = types.newtable()
                    local inner = build(entry.read, false) :: any
                    arm:setreadproperty(types.singleton("name"), name)
                    arm:setreadproperty(types.singleton("args"), inner)
                    arms = if arms == nil then arm else types.unionof(arms, arm)
                end
                field(types.singleton("command"), if arms == nil then types.never else arms)
            else
                for name, entry in given:properties() do
                    local param = entry.read :: any
                    local value = if param:is("table") then param:readproperty(types.singleton("value")) else nil
                    local presence = if param:is("table") then param:readproperty(types.singleton("presence")) else nil
                    if isOpen(param) then
                        field(name, types.any)
                    elseif value == nil or presence == nil then
                        table.insert(problems, `'{name:value()}' must come from a function such as cli.string.`)
                        field(name, types.any)
                    else
                        local missing = if presence:is("singleton") then presence:value() else "unset"
                        if missing == "optional" or missing == "unsure" or (missing == "unset" and section == "options") then
                            value = types.optional(value)
                        end
                        field(name, value)
                    end
                end
            end
        end
        return if open then types.any else result
    end
    local result = build(spec, true)
    if #problems > 0 then
        if not result:is("table") then
            result = types.newtable()
        end
        table.sort(problems)
        result:setproperty(types.singleton("\1"), types.singleton("\1" .. table.concat(problems, "\1")))
    end
    return result
end

-- Args for a whole command line, which also needs a name.
export type function LineArgs(spec)
    local result = Args(spec)
    if spec:is("table") and result:is("table") and spec:readproperty(types.singleton("name")) == nil then
        local key = types.singleton("\1")
        local others = result:readproperty(key)
        local problem = "\1The command line needs a 'name', which the help and the errors show."
        result:setproperty(key, types.singleton(problem .. (if others then others:value() else "")))
    end
    return result
end

export type Parsed<A> =
    {read kind: "args", read args: A}
    | {read kind: "help", read text: string}
    | {read kind: "error", read message: string}

export type Context = envTypes.Context & ioTypes.WriteContext & process.ExitContext

type Settings = {
    default: any, env: string?, help: string?, optional: boolean?,
    placeholder: string?, required: boolean?, short: string?,
}
type Kind = "string" | "number" | "integer" | "flag" | "choice" | "custom" | "list"
type Made = {
    kind: Kind, settings: Settings, order: number,
    choices: {[string]: string}?, read: ((text: string) -> any)?, item: Made?,
}
type Entry = {name: string, label: string, placeholder: string, param: Made}
type Child = {name: string, word: string, order: number, command: Command}
type Command = {
    about: string?, arguments: {Entry}, options: {Entry}, commands: {Child}?,
    version: string?, long: {[string]: Entry}, short: {[string]: Entry},
}

local SETTINGS: {[string]: string} = {
    env = "string", help = "string", placeholder = "string", short = "string",
    default = "any", optional = "true", required = "true",
}
-- The largest whole number that every smaller one can be told apart from.
local LARGEST = 9007199254740991

-- A table does not keep the order of its fields. Luau calls the functions in a table constructor
-- from top to bottom, so the number that each call takes is the order of declaration.
local count = 0
local made: {[any]: Made} = setmetatable({}, {__mode = "k"}) :: any
local commands: {[any]: number} = setmetatable({}, {__mode = "k"}) :: any

-- Raises at the caller of the public function that called `param`.
local function param(func: string, kind: Kind, settings: any): any
    if type(settings) ~= "table" then
        error(`cli.{func}: expected a table of settings, got {type(settings)}`, 3)
    end
    for name, value in settings do
        local expected = SETTINGS[name]
        if expected == nil then
            error(`cli.{func}: unknown setting '{name}'. Accepted settings: default, env, help, optional, placeholder, required, short.`, 3)
        elseif kind == "flag" and name ~= "help" and name ~= "short" then
            error(`cli.flag: unknown setting '{name}'. A flag accepts help and short.`, 3)
        elseif expected == "string" and type(value) ~= "string" then
            error(`cli.{func}: '{name}' must be a string`, 3)
        elseif expected == "true" and value ~= true then
            error(`cli.{func}: '{name}' must be true, or left out`, 3)
        end
    end
    local first: string? = nil
    for _, name in {"required", "default", "optional"} do
        if settings[name] ~= nil then
            if first then
                error(`cli.{func}: '{first}' and '{name}' exclude each other`, 3)
            end
            first = name
        end
    end
    local short = settings.short
    if short ~= nil and not string.match(short, "^%a$") then
        error(`cli.{func}: 'short' must be one letter, got '{short}'`, 3)
    elseif short == "h" then
        error(`cli.{func}: 'short' cannot be 'h', which prints the help`, 3)
    end
    count += 1
    local result = {}
    made[result] = {kind = kind, settings = table.clone(settings), order = count}
    return result
end

local function string_<Settings>(settings: Settings): Param<string, Presence<Settings, string>>
    local result = param("string", "string", settings)
    local default = made[result].settings.default
    if default ~= nil and type(default) ~= "string" then
        error("cli.string: 'default' must be a string", 2)
    end
    return result
end

local function number<Settings>(settings: Settings): Param<number, Presence<Settings, number>>
    local result = param("number", "number", settings)
    local default = made[result].settings.default
    if default ~= nil and type(default) ~= "number" then
        error("cli.number: 'default' must be a number", 2)
    end
    return result
end

local function integer<Settings>(settings: Settings): Param<number, Presence<Settings, number>>
    local result = param("integer", "integer", settings)
    local default = made[result].settings.default
    if default ~= nil and (type(default) ~= "number" or default % 1 ~= 0) then
        error("cli.integer: 'default' must be a whole number", 2)
    end
    return result
end

local function flag<Settings>(settings: Settings): Param<boolean, FlagPresence<Settings>>
    return param("flag", "flag", settings)
end

local function choice<Choices, Settings>(
    choices: Choices, settings: Settings
): Param<Keys<Choices>, ChoicePresence<Choices, Settings>>
    local result = param("choice", "choice", settings)
    if type(choices) ~= "table" or next(choices :: any) == nil then
        error("cli.choice: expected a table of choices, such as {json = \"One object per line\"}", 2)
    end
    for name, help in choices :: any do
        if type(name) ~= "string" or type(help) ~= "string" then
            error("cli.choice: each choice is a name with a help text, such as {json = \"One object per line\"}", 2)
        end
    end
    local default = made[result].settings.default
    if default ~= nil and (choices :: any)[default] == nil then
        error(`cli.choice: the default '{default}' is not one of the choices`, 2)
    end
    made[result].choices = table.clone(choices :: any)
    return result
end

local function custom<T, Settings>(read: (text: string) -> T, settings: Settings): Param<T, Presence<Settings, T>>
    local result = param("custom", "custom", settings)
    if type(read) ~= "function" then
        error(`cli.custom: expected a function that reads the text, got {type(read)}`, 2)
    end
    made[result].read = read
    return result
end

local function list<Item>(item: Item): Param<{ValueOf<Item>}, ListPresence<Item>>
    local inner = made[item :: any]
    if inner == nil or inner.kind == "list" or inner.kind == "flag" then
        error("cli.list: expected one value, such as cli.string({})", 2)
    end
    for _, name in {"default", "env", "optional"} do
        if (inner.settings :: any)[name] ~= nil then
            error(`cli.list: a list takes no '{name}' setting`, 2)
        end
    end
    count += 1
    local result: any = {}
    made[result] = {kind = "list", settings = inner.settings, order = count, item = inner}
    return result
end

local function command<Spec>(spec: Spec): Spec
    local value: any = spec
    if type(value) ~= "table" then
        error(`cli.command: expected a table, got {type(value)}`, 2)
    end
    count += 1
    commands[value] = count
    return spec
end

local function dashed(name: string): string
    return (string.gsub(name, "_", "-"))
end

-- Whether a value can be missing from the command line.
local function omissible(entry: Entry): boolean
    local settings = entry.param.settings
    return settings.optional ~= nil or settings.default ~= nil or (entry.param.kind == "list" and not settings.required)
end

-- Checks a description and puts it in order. Raises text without a position: the public function
-- adds the caller's.
local function compile(spec: any, where: string, top: boolean): Command
    local function fail(message: string): never
        error(if where == "" then message else `{where}: {message}`, 0)
    end
    for name, value in spec do
        if name == "about" or (top and (name == "name" or name == "version")) then
            if type(value) ~= "string" then
                fail(`'{name}' must be a string`)
            end
        elseif name ~= "arguments" and name ~= "options" and name ~= "commands" then
            fail(`unknown field '{name}'. Accepted fields: about, arguments, commands, options{if top then ", name, version" else ""}.`)
        elseif type(value) ~= "table" then
            fail(`'{name}' must be a table`)
        end
    end
    local result: Command = {about = spec.about, version = spec.version, arguments = {}, options = {}, long = {}, short = {}}
    local seen: {[string]: boolean} = {}
    local function declare(name: any)
        if type(name) ~= "string" or not string.match(name, "^%a[%w_]*$") then
            fail(`'{name}' is not a name of letters, digits and underscores`)
        elseif seen[name] then
            fail(`'{name}' is declared twice`)
        elseif name == "help" or (name == "version" and result.version) then
            fail(`'{name}' cannot be declared, because --{name} prints it`)
        end
        seen[name] = true
    end
    if spec.commands then
        declare("command")
    end
    for _, section in {"arguments", "options"} do
        local entries: {Entry} = (result :: any)[section]
        for name, value in spec[section] or {} do
            declare(name)
            local item = made[value]
            if item == nil then
                fail(`'{name}' must come from a function such as cli.string`)
            end
            local placeholder = item.settings.placeholder or string.upper(name)
            local label = if section == "options" then "--" .. dashed(name) else placeholder
            table.insert(entries, {name = name, label = label, placeholder = placeholder, param = item})
        end
        table.sort(entries, function(a: Entry, b: Entry)
            if a.param.order == b.param.order then
                return a.name < b.name
            end
            return a.param.order < b.param.order
        end)
    end
    for index, entry in result.arguments do
        local previous = result.arguments[index - 1]
        if entry.param.kind == "flag" then
            fail(`'{entry.name}' is a flag, which belongs in options`)
        elseif entry.param.settings.short then
            fail(`'{entry.name}' is an argument, which has no 'short'`)
        elseif previous and previous.param == entry.param then
            fail(`'{previous.name}' and '{entry.name}' are the same value, which has one place. Describe each with its own call`)
        elseif previous and previous.param.kind == "list" then
            fail(`'{previous.name}' takes all the arguments that are left, so '{entry.name}' cannot follow it`)
        elseif previous and omissible(previous) and not omissible(entry) then
            fail(`'{entry.name}' is required, so it cannot follow '{previous.name}', which can be left out`)
        elseif spec.commands and (entry.param.kind == "list" or omissible(entry)) then
            fail(`'{entry.name}' comes before a command, so it must be one required value`)
        end
    end
    for _, entry in result.options do
        local word = dashed(entry.name)
        if result.long[word] then
            fail(`'{entry.name}' is declared twice`)
        end
        result.long[word] = entry
        local short = entry.param.settings.short
        if short then
            if result.short[short] or (short == "V" and result.version) then
                fail(`'-{short}' is declared twice`)
            end
            result.short[short] = entry
        end
    end
    if spec.commands then
        local children: {Child} = {}
        for name, child in spec.commands do
            if type(name) ~= "string" or not string.match(name, "^%a[%w_]*$") then
                fail(`'{name}' is not a name of letters, digits and underscores`)
            elseif commands[child] == nil then
                fail(`command '{name}' must come from cli.command`)
            end
            local inner = compile(child, if where == "" then name else `{where} {name}`, false)
            table.insert(children, {name = name, word = dashed(name), command = inner, order = commands[child]})
        end
        if #children == 0 then
            fail("'commands' is empty")
        end
        table.sort(children, function(a: Child, b: Child)
            return if a.order == b.order then a.name < b.name else a.order < b.order
        end)
        result.commands = children
    end
    return result
end

local function names(choices: {[string]: string}): {string}
    local result = {}
    for name in choices do
        table.insert(result, name)
    end
    table.sort(result)
    return result
end

-- `line` is the script and the commands before this one, with what each of them needs.
local function needs(line: string, spec: Command): string
    local parts = {line}
    local hidden = 0
    for _, entry in spec.options do
        if entry.param.settings.required then
            table.insert(parts, `{entry.label} {entry.placeholder}`)
        else
            hidden += 1
        end
    end
    if hidden > 0 then
        table.insert(parts, 2, "[OPTIONS]")
    end
    for _, entry in spec.arguments do
        local text = entry.placeholder .. (if entry.param.kind == "list" then "..." else "")
        table.insert(parts, if omissible(entry) then `[{text}]` else text)
    end
    return table.concat(parts, " ")
end

local function usage(line: string, spec: Command): string
    return `usage: {needs(line, spec)}{if spec.commands then " COMMAND" else ""}`
end

type Row = {left: string, text: string, below: {[string]: string}?}

local function section(title: string, rows: {Row}): string
    if #rows == 0 then
        return ""
    end
    local width = 0
    for _, row in rows do
        width = math.max(width, #row.left)
    end
    local lines = {"", title .. ":"}
    local function add(line: string)
        table.insert(lines, (string.gsub(line, "%s+$", "")))
    end
    for _, row in rows do
        local indent = "\n" .. string.rep(" ", width + 4)
        add(`  {row.left}{string.rep(" ", width - #row.left)}  {string.gsub(row.text, "\n", indent)}`)
        if row.below then
            local list = names(row.below)
            local widest = 0
            for _, name in list do
                widest = math.max(widest, #name)
            end
            for _, name in list do
                add(`{string.rep(" ", width + 6)}{name}{string.rep(" ", widest - #name)}  {row.below[name]}`)
            end
        end
    end
    return table.concat(lines, "\n") .. "\n"
end

local function row(left: string, item: Made, isOption: boolean): Row
    local settings = item.settings
    local parts: {string} = {}
    if settings.help and settings.help ~= "" then
        table.insert(parts, settings.help)
    end
    local choices = (item.item or item).choices
    local explained = false
    for _, help in choices or {} do
        explained = explained or help ~= ""
    end
    if choices and not explained then
        table.insert(parts, `[{table.concat(names(choices), ", ")}]`)
    end
    -- The usage line shows which arguments are required.
    if settings.required and isOption then
        table.insert(parts, "[required]")
    end
    -- A custom default can be a table, which has no useful text.
    if settings.default ~= nil and type(settings.default) ~= "table" then
        table.insert(parts, `[default: {settings.default}]`)
    end
    if settings.env then
        table.insert(parts, `[env: {settings.env}]`)
    end
    return {left = left, text = table.concat(parts, " "), below = if explained then choices else nil}
end

local function help(line: string, spec: Command): string
    local arguments: {Row}, options: {Row}, children: {Row} = {}, {}, {}
    for _, child in spec.commands or {} do
        table.insert(children, {left = child.word, text = child.command.about or ""})
    end
    for _, entry in spec.arguments do
        table.insert(arguments, row(entry.placeholder, entry.param, false))
    end
    for _, entry in spec.options do
        local short = entry.param.settings.short
        local value = if entry.param.kind == "flag" then "" else " " .. entry.placeholder
        table.insert(options, row(`{if short then `-{short}, ` else "    "}{entry.label}{value}`, entry.param, true))
    end
    table.insert(options, {left = "-h, --help", text = "Print this help"})
    if spec.version then
        table.insert(options, {left = "-V, --version", text = "Print the version"})
    end
    return (if spec.about then spec.about .. "\n\n" else "") .. usage(line, spec) .. "\n"
        .. section("Commands", children) .. section("Arguments", arguments) .. section("Options", options)
end

-- Returns whether the text is acceptable, then the value or the reason.
local function convert(item: Made, text: string): (boolean, any)
    if item.kind == "list" then
        return convert(item.item :: Made, text)
    elseif item.kind == "number" or item.kind == "integer" then
        -- tonumber also reads "0x10", " 1 ", "inf" and "nan".
        local plain = string.match(text, "^[+-]?%d") or string.match(text, "^[+-]?%.%d")
        local value = if plain and not string.match(text, "[xXbB_%s]") then tonumber(text) else nil
        if item.kind == "number" then
            if value == nil or math.abs(value) == math.huge then
                return false, `expected a number, got '{text}'`
            end
        elseif value == nil or not string.match(text, "^[+-]?%d+$") then
            return false, `expected a whole number, got '{text}'`
        elseif math.abs(value) > LARGEST then
            return false, `'{text}' is too large. The limit is {string.format("%.0f", LARGEST)}`
        end
        return true, value
    elseif item.kind == "choice" then
        local choices = item.choices :: {[string]: string}
        if choices[text] == nil then
            return false, `expected {table.concat(names(choices), ", ")}, got '{text}'`
        end
    elseif item.kind == "custom" then
        local ok, value = pcall(item.read :: (string) -> any, text)
        if ok and value == nil then
            error("the function given to cli.custom returned nil. To refuse a value, call error(message, 0)", 0)
        end
        return ok, if ok then value else tostring(value)
    end
    return true, text
end

type Outcome = {kind: "args", args: {[string]: any}} | {kind: "help", text: string} | {kind: "error", message: string}

-- `path` is what comes before `--help` to get the help of this command, and `line` is the start of
-- its usage line. `ended` is whether `--` came before.
local function read_line(
    argv: {string}, index: number, spec: Command, path: string, line: string, ended: boolean,
    environment: (string) -> string?
): Outcome
    local result: {[string]: any} = {}
    local function fail(message: string): Outcome
        return {kind = "error", message = `{message}\n{usage(line, spec)}\ntry '{path} --help'`}
    end
    local function put(entry: Entry, text: string, source: string?): Outcome?
        local ok, value = convert(entry.param, text)
        if not ok then
            return fail(`{entry.label}{if source then " from " .. source else ""}: {value}`)
        elseif entry.param.kind == "list" then
            result[entry.name] = result[entry.name] or {}
            table.insert(result[entry.name], value)
        elseif result[entry.name] ~= nil then
            return fail(`{entry.label} is given twice`)
        else
            result[entry.name] = value
        end
        return nil
    end
    local function negative(token: string): boolean
        return string.match(token, "^%-%.?%d") ~= nil and tonumber(token) ~= nil
    end
    -- `attached` is the value in the same word, as in --limit=3 and -n3.
    local function option(entry: Entry, attached: string?): Outcome?
        if entry.param.kind == "flag" then
            if attached then
                return fail(`{entry.label} takes no value`)
            end
            result[entry.name] = true
            return nil
        end
        if attached then
            return put(entry, attached)
        end
        index += 1
        local text = argv[index] :: string?
        if text == nil then
            return fail(`{entry.label} needs a value`)
        elseif text ~= "-" and string.sub(text, 1, 1) == "-" and not negative(text) then
            return fail(`{entry.label} needs a value. Write {entry.label}={text} if '{text}' is the value`)
        end
        return put(entry, text)
    end
    -- The letters of one word, such as -v, -n3 and -vn3.
    local function letters(token: string): Outcome?
        for at = 2, #token do
            local letter = string.sub(token, at, at)
            if letter == "h" then
                return {kind = "help", text = help(line, spec)}
            elseif letter == "V" and spec.version then
                return {kind = "help", text = `{path} {spec.version}\n`}
            end
            local entry = spec.short[letter]
            if entry == nil then
                return fail(`unknown option '-{letter}'{if #token > 2 then ` in '{token}'` else ""}`)
            elseif entry.param.kind ~= "flag" then
                local rest = string.gsub(string.sub(token, at + 1), "^=", "")
                return option(entry, if at == #token then nil else rest)
            end
            if string.sub(token, at + 1, at + 1) == "=" then
                return option(entry, "")
            end
            option(entry)
        end
        return nil
    end

    local slot = 1
    -- The arguments as a shell reads them, each with a space before it.
    local words: {string} = {}
    while index <= #argv do
        local token = argv[index]
        local failed: Outcome? = nil
        if ended or token == "-" or string.sub(token, 1, 1) ~= "-" or negative(token) then
            local entry = spec.arguments[slot]
            if entry then
                failed = put(entry, token)
                table.insert(words, " " .. (if string.match(token, "^[%w%%+,./:=@_-]+$") then token
                    else `"{string.gsub(token, '["\\$`]', "\\%0")}"`))
                if entry.param.kind ~= "list" then
                    slot += 1
                end
            elseif spec.commands then
                for _, child in spec.commands do
                    if child.word == token then
                        -- After `--` no word asks for help, so the hint stays at the command before it.
                        local before = if ended then path else `{path}{table.concat(words)} {token}`
                        local inner = read_line(
                            argv, index + 1, child.command, before, `{needs(line, spec)} {token}`, ended, environment
                        )
                        if inner.kind ~= "args" then
                            return inner
                        end
                        result.command = {name = child.name, args = inner.args}
                    end
                end
                if result.command == nil then
                    return fail(`unknown command '{token}'`)
                end
                break
            else
                return fail(`unexpected argument '{token}'`)
            end
        elseif token == "--" then
            ended = true
        elseif string.sub(token, 1, 2) == "--" then
            local word, attached = string.match(token, "^%-%-([^=]*)=?(.*)$")
            local entry = spec.long[word :: string]
            if entry then
                failed = option(entry, if string.find(token, "=", 1, true) then attached else nil)
            elseif token == "--help" then
                return {kind = "help", text = help(line, spec)}
            elseif token == "--version" and spec.version then
                return {kind = "help", text = `{path} {spec.version}\n`}
            else
                return fail(`unknown option '--{word}'`)
            end
        else
            failed = letters(token)
        end
        if failed then
            return failed
        end
        index += 1
    end

    for section, entries in {spec.arguments, spec.options} do
        for _, entry in entries do
            local settings = entry.param.settings
            local fallback = if result[entry.name] == nil and settings.env then environment(settings.env) else nil
            if fallback then
                local failed = put(entry, fallback, settings.env)
                if failed then
                    return failed
                end
            end
            if result[entry.name] == nil then
                if settings.required or (section == 1 and not omissible(entry)) then
                    return fail(`{entry.label} is required`)
                end
                result[entry.name] = if entry.param.kind == "flag" then false
                    elseif entry.param.kind == "list" then {}
                    else settings.default
            end
        end
    end
    if spec.commands and result.command == nil then
        return fail("a command is required")
    end
    return {kind = "args", args = result}
end

-- Raises at the caller of the public function.
local function start(func: string, argv: any, spec: any, environment: (string) -> string?): Outcome
    if type(argv) ~= "table" then
        error(`cli.{func}: expected the array of arguments, got {type(argv)}`, 3)
    elseif type(spec) ~= "table" or type(spec.name) ~= "string" then
        error(`cli.{func}: expected a table with a 'name', which the help and the errors show`, 3)
    end
    local ok, compiled = pcall(compile, spec, "", true)
    if not ok then
        error(`cli.{func}: {compiled}`, 3)
    end
    return read_line(argv, 1, compiled :: any, spec.name, spec.name, false, environment)
end

local function try_parse<Spec>(argv: {string}, spec: Spec, environment: {[string]: string}?): Parsed<LineArgs<Spec>>
    return start("try_parse", argv, spec, function(name)
        return if environment then environment[name] else nil
    end) :: any
end

local function parse<Spec>(ctx: Context, argv: {string}, spec: Spec): LineArgs<Spec>
    check(ctx, "env", "cli.parse")
    local outcome = start("parse", argv, spec, function(name)
        return env.get(ctx, name)
    end)
    if outcome.kind == "help" then
        io.write(ctx, outcome.text)
        process.exit(ctx, 0)
    elseif outcome.kind == "error" then
        process.exit(ctx, 2, `{(spec :: any).name}: {outcome.message}`)
    end
    return (outcome :: any).args
end

return {
    parse = parse,
    try_parse = try_parse,
    command = command,
    flag = flag,
    string = string_,
    number = number,
    integer = integer,
    choice = choice,
    custom = custom,
    list = list,
}
