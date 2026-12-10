--!strict
local rows = require("./rows")
local host = require("./host")

local function refresh(row: rows.Row): rows.Row
    return rows.discount(10, row)
end

return {
    refresh = refresh,
    main = function(_ctx: unknown, argv: host.Args)
        local row = refresh({label = argv[1] or "tea", price = 5, quantity = 4, total = 0})
        print(("%s %.2f"):format(row.label, row.total))
        return row
    end,
    tasks = {
        ["echo-args"] = function(_ctx: unknown, argv: host.Args)
            print(table.concat(argv, "|"))
        end,
        ["exit-code"] = function(ctx: host.Context, argv: host.Args)
            print(ctx.process.run(argv, {cwd = "."}).status)
        end,
    },
}
