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
-- The journal modes a script may set. Both keep rollback and crash recovery.
export type JournalMode = "delete" | "wal"
export type Transaction = Statements & {
    read execute_many: (Transaction, string, {Parameters}) -> number,
    -- The schema version of the file, SQLite's user_version: a whole number in the signed 32-bit range.
    read user_version: (Transaction) -> number,
    -- Commits or rolls back with the rest of the transaction.
    read set_user_version: (Transaction, number) -> (),
}
export type Connection = Statements & {
    read transaction: <R...>(Connection, (Transaction) -> (R...)) -> (R...),
    read user_version: (Connection) -> number,
    -- The current mode in lowercase. A file from another program can be in a mode a script may not set.
    read journal_mode: (Connection) -> string,
    -- Needs an idle connection. Raises an error when SQLite keeps another mode.
    read set_journal_mode: (Connection, JournalMode) -> (),
}
export type Reader = {
    read query: (Reader, string, Parameters?) -> Result,
    read user_version: (Reader) -> number,
    read journal_mode: (Reader) -> string,
}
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
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    return provider.with_open(path, use)
end

local function withReadOnly<R...>(ctx: Context, path: string, use: (Reader) -> (R...)): (R...)
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    local open = assert(provider.with_read_only, "host does not provide a read-only SQLite opener")
    return open(path, use)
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
    with_read_only = withReadOnly, with_owned_file = withOwned,
})
