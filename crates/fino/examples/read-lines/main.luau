--!strict
local fs = require("@fino/fs")
local types = require("@fino/fs-types")

return {
    ["read-input"] = fs.read_lines,
    read_lines = fs.read_lines,
    main = function(ctx: types.Context, argv: {string})
        local lines = fs.read_lines(ctx, assert(argv[1], "expected a file path"))
        print(table.concat(lines, "|"))
        return lines
    end,
}
