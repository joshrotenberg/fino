--!strict
export type TargetKind = "file" | "directory"

return function(root: string, symlink: (string, string, TargetKind?) -> (), probeEmpty: boolean)
    local function attempt(target: string, link: string, targetKind: TargetKind?): string
        local ok = pcall(symlink, target, root .. "/" .. link, targetKind)
        return if ok then "ok" else "error"
    end

    local results = {
        attempt(root .. "/file", "links/absolute"),
        attempt(".././file", "links/relative", "file"),
        attempt("../directory", "links/directory", "directory"),
        attempt("../missing", "links/dangling"),
        attempt("other", "file"),
        attempt("other", "links/relative"),
        attempt("other", "links/dangling"),
        attempt("file", "absent/link"),
        attempt("file", "links/trailing/"),
    }
    if probeEmpty then
        table.insert(results, attempt("", "links/empty-target"))
    end
    return table.concat(results, " ")
end
