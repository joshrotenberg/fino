--!strict
return function(root: string, mkdir: (string, boolean?) -> ())
    local function attempt(path: string, parents: boolean?): string
        local ok = pcall(mkdir, root .. "/" .. path, parents)
        return if ok then "ok" else "error"
    end

    return table.concat({
        attempt("leaf"),
        attempt("leaf", false),
        attempt("missing/child"),
        attempt("nested/child", true),
        attempt("nested/child", true),
        attempt("file"),
        attempt("file", true),
        attempt("file/child", true),
    }, " ")
end
