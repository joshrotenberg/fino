--!strict
local check = require("@fino/context-check").check
export type Null = {read kind: "null"}
export type Integer = {read kind: "integer", read decimal: string}
export type Value = Null | Integer | string | number | buffer
export type Parameters = {Value}
export type Result = {columns: {string}, rows: {{Value}}}
export type Statements = {
    read execute: (Statements, string, Parameters?) -> number,
    read query: (Statements, string, Parameters?) -> Result,
}
export type Transaction = Statements & {
    read execute_many: (Transaction, string, {Parameters}) -> number,
}
export type Connection = Statements & {
    read transaction: <R...>(Connection, (Transaction) -> (R...)) -> (R...),
}
export type Reader = {read query: (Reader, string, Parameters?) -> Result}
type Open = <R...>(string, (Connection) -> (R...)) -> (R...)
type OpenReadOnly = <R...>(string, (Reader) -> (R...)) -> (R...)
type OpenOwned = <R...>(string, ((Reader) -> ())?, (Connection) -> (R...)) -> (R...)
export type Context = {
    read sqlite: {
        read with_open: Open,
        read with_snapshot: Open?,
        read with_read_only: OpenReadOnly?,
        read with_owned_file: OpenOwned?,
    }?,
}

local null: Null = {kind = "null"}
table.freeze(null)

local function integer(decimal: string): Integer
    local value: Integer = {kind = "integer", decimal = decimal}
    return table.freeze(value)
end

local function withOpen<R...>(ctx: Context, path: string, use: (Connection) -> (R...)): (R...)
    check(ctx, "sqlite", "sqlite.with_open", true)
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    return provider.with_open(path, use)
end

local function withReadOnly<R...>(ctx: Context, path: string, use: (Reader) -> (R...)): (R...)
    check(ctx, "sqlite", "sqlite.with_read_only", true)
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    local open = assert(provider.with_read_only, "host does not provide a read-only SQLite opener")
    return open(path, use)
end

local function withOwned<R...>(ctx: Context, path: string, validate: ((Reader) -> ())?, use: (Connection) -> (R...)): (R...)
    check(ctx, "sqlite", "sqlite.with_owned_file", true)
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    return assert(provider.with_owned_file, "host does not provide exclusive SQLite journal ownership")(path, validate, use)
end

local function withSnapshot<R...>(ctx: Context, path: string, use: (Connection) -> (R...)): (R...)
    check(ctx, "sqlite", "sqlite.with_snapshot", true)
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    local snapshot = assert(provider.with_snapshot, "host does not provide SQLite snapshots")
    return snapshot(path, use)
end

return table.freeze({
    null = null, integer = integer, with_open = withOpen, with_snapshot = withSnapshot,
    with_read_only = withReadOnly, with_owned_file = withOwned,
})
