--!strict
return function(request: (string) -> (number, string))
    local function result(path: string): string
        local ok, status, body = pcall(request, path)
        return if ok then tostring(status) .. ":" .. body else "error"
    end
    print("absolute=" .. result("/absolute") .. " relative=" .. result("/relative")
        .. " bare=" .. result("/bare-relative") .. " loop=" .. result("/loop"))
end
