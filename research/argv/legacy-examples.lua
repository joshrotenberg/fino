return function(argparse, wrapper, implementation, program, argv)
    local file = program == "file-summary"
    assert(file or program == "journal")
    local function limit(token)
        local n = token:match("^%d+$") and tonumber(token)
        if not n or n < 1 or n > 2^53 - 1 then return nil, "--limit expects a positive integer" end
        return n
    end
    local function parse_builder()
        local p = argparse(program):add_help(false)
        local command
        if file then
            p:argument("directory")
            p:flag("-r --recursive")
            p:option("--format"):default("text"):choices({"text", "csv"})
        else
            command = p:command("replay"):add_help(false)
            command:argument("database")
            command:option("--limit"):default("10"):convert(limit)
        end
        -- Render the two fixture help requests without upstream's print-and-exit action.
        if #argv == 1 and argv[1] == "--help" then return p:get_help() end
        if command and #argv == 2 and argv[1] == "replay" and argv[2] == "--help" then return command:get_help() end
        local ok, result = p:pparse(argv)
        if not ok then return "error: " .. result end
        if file then return ("%s %s %s"):format(result.directory, tostring(result.recursive == true), result.format) end
        return ("%s %d"):format(result.database, result.limit)
    end
    local function parse_wrapper()
        local spec = {name = file and program or "journal replay", operand = file and "DIRECTORY" or "DATABASE",
            options = {{name = "help", short = "h", kind = "flag"}}}
        if file then
            table.insert(spec.options, {name = "recursive", short = "r", kind = "flag"})
            table.insert(spec.options, {name = "format", kind = "string", metavar = "FORMAT"})
        else
            if argv[1] ~= "replay" then return "error: expected journal replay" end
            argv = {table.unpack(argv, 2)}
            table.insert(spec.options, {name = "limit", kind = "string", metavar = "N"})
        end
        local result, failure = wrapper.parse(spec, argv)
        if not result then return failure.kind .. ": " .. failure.message end
        if result.options.help then return wrapper.help(spec) end
        if #result.arguments ~= 1 then return "error: expected one operand" end
        local value = result.arguments[1]
        if not file then
            local n, err = limit(result.options.limit or "10")
            if not n then return "error: " .. err end
            return ("%s %d"):format(value, n)
        end
        local format = result.options.format or "text"
        if format ~= "text" and format ~= "csv" then return "error: --format expects text or csv" end
        return ("%s %s %s"):format(value, tostring(result.options.recursive), format)
    end
    if implementation == "builder" then return parse_builder() end
    assert(implementation == "wrapper")
    return parse_wrapper()
end
