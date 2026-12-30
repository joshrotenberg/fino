--!strict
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
-- busy_timeout_ms: how long to wait for a lock held elsewhere. Default 5000, 0 fails at once.
export type OpenOptions = {read busy_timeout_ms: number?}
-- mode "immediate" takes the write lock at the start, so a read followed by a write cannot fail on the lock upgrade.
export type TransactionOptions = {read mode: ("deferred" | "immediate")?}
-- busy: another connection holds the lock, retry the whole call. locked: a conflict inside one connection or a shared cache.
export type Failure = {read kind: "busy" | "locked", read message: string}
export type Connection = Statements & {
    read transaction: <R...>(Connection, (Transaction) -> (R...), TransactionOptions?) -> (R...),
}
export type Reader = {read query: (Reader, string, Parameters?) -> Result}
type Open = <R...>(string, (Connection) -> (R...), OpenOptions?) -> (R...)
type OpenReadOnly = <R...>(string, (Reader) -> (R...), OpenOptions?) -> (R...)
type OpenSnapshot = <R...>(string, (Connection) -> (R...)) -> (R...)
type OpenOwned = <R...>(string, ((Reader) -> ())?, (Connection) -> (R...)) -> (R...)
export type Context = {
    read sqlite: {
        read with_open: Open,
        read with_snapshot: OpenSnapshot?,
        read with_read_only: OpenReadOnly?,
        read with_owned_file: OpenOwned?,
        read failure: ((unknown) -> Failure?)?,
    }?,
}

local null: Null = {kind = "null"}
table.freeze(null)

local function integer(decimal: string): Integer
    local value: Integer = {kind = "integer", decimal = decimal}
    return table.freeze(value)
end

local function withOpen<R...>(ctx: Context, path: string, use: (Connection) -> (R...), options: OpenOptions?): (R...)
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    -- A provider written before the options existed takes exactly two arguments.
    if options == nil then
        return provider.with_open(path, use)
    end
    return provider.with_open(path, use, options)
end

local function withReadOnly<R...>(ctx: Context, path: string, use: (Reader) -> (R...), options: OpenOptions?): (R...)
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    local open = assert(provider.with_read_only, "host does not provide a read-only SQLite opener")
    if options == nil then
        return open(path, use)
    end
    return open(path, use, options)
end

local function failure(ctx: Context, err: unknown): Failure?
    local provider = ctx.sqlite
    local classify = if provider then provider.failure else nil
    return if classify then classify(err) else nil
end

local function withOwned<R...>(ctx: Context, path: string, validate: ((Reader) -> ())?, use: (Connection) -> (R...)): (R...)
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    return assert(provider.with_owned_file, "host does not provide exclusive SQLite journal ownership")(path, validate, use)
end

local function withSnapshot<R...>(ctx: Context, path: string, use: (Connection) -> (R...)): (R...)
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    local snapshot = assert(provider.with_snapshot, "host does not provide SQLite snapshots")
    return snapshot(path, use)
end

return table.freeze({
    null = null, integer = integer, with_open = withOpen, with_snapshot = withSnapshot,
    with_read_only = withReadOnly, with_owned_file = withOwned, failure = failure,
})
