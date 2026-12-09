--!strict
local fs = require("@fino/fs-types")
local path = require("@fino/path-types")

export type Context = fs.ListingContext & path.Context
export type Depth = number?
export type Entry = {path: string, name: string, kind: fs.Kind, depth: number}

type List = (fs.ListingContext, string) -> fs.Entries
type Directory = {path: string, depth: number}
type Frame = {directory: Directory, entries: fs.Entries, index: number}

local function walk(ctx: Context, list: List, root: string, maxDepth: Depth): () -> Entry?
    if maxDepth ~= nil then
        assert(maxDepth >= 0 and maxDepth % 1 == 0, "walk depth must be a non-negative integer")
    end
    local limit = maxDepth or math.huge
    local pending: Directory? = if limit > 0 then {path = root, depth = 1} else nil
    local stack: {Frame} = {}

    return function(): Entry?
        local directory = pending
        if directory ~= nil then
            local entries = list(ctx, directory.path)
            table.insert(stack, {directory = directory, entries = entries, index = 1})
            pending = nil
        end

        while #stack > 0 do
            local frame = stack[#stack]
            local item = frame.entries[frame.index]
            if item == nil then
                table.remove(stack)
            else
                local found = ctx.path.join(frame.directory.path, item.name)
                local depth = frame.directory.depth
                frame.index += 1
                if item.kind == "directory" and depth < limit then
                    pending = {path = found, depth = depth + 1}
                end
                return {path = found, name = item.name, kind = item.kind, depth = depth}
            end
        end
        return nil
    end
end

return {walk = walk}
