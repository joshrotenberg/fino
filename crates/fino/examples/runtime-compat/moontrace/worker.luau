--!strict
local contract = require("./contract")

local function renderTile(request: contract.Request): contract.Reply
    assert(request.width == 1 and request.yStart == 0 and request.yEnd == 1 and request.aovs == false)
    local width = request.width
    request.width = 0 -- Only the child's copy should change.

    local color = buffer.create(12)
    buffer.writef32(color, 0, width / 4)
    buffer.writef32(color, 4, 0.5)
    buffer.writef32(color, 8, 1)
    return {
        color = buffer.tostring(color),
        albedo = "",
        normal = "",
        stats = { directClamped = 0, directTests = width },
    }
end

return { renderTile = renderTile }
