--!strict

local function count(text: string): number
    local _, breaks = string.gsub(text, "\n", "")
    if #text > 0 and string.sub(text, -1) ~= "\n" then
        return breaks + 1
    end
    return breaks
end

return {count = count}
