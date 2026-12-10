--!strict
local fs = require("@fino/fs")
local types = require("@fino/fs-types")

return {
    ["read-input"] = fs["read-lines"],
    ["read-lines"] = fs["read-lines"],
    main = function(ctx: types.Context, argv: {string})
        local lines = fs["read-lines"](ctx, assert(argv[1], "expected a file path"))
        print(table.concat(lines, "|"))
        return lines
    end,
}
