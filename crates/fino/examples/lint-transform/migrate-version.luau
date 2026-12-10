local query = require("@std/syntax/query")
local ast = require("@std/syntax/utils")

return function(ctx)
    local literals = query.findAllFromRoot(ctx.parseresult.root, ast.isExprConstantString)
    return literals:replace(function(node)
        return if node.token.text == "v1" then '"v2"' else nil
    end)
end
