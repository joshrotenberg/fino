--!strict
local check = require("@fino/context-check").check
export type Null = {read kind: "null"}
export type Integer = {read kind: "integer", read decimal: string}
export type Value = Null | Integer | string | number | buffer
export type Parameters = {Value}
export type Result = {columns: {string}, rows: {{Value}}}
-- One row by column name.
export type Record = {[string]: Value}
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
-- busy_timeout: how many seconds to wait for a lock held elsewhere. Default 5, 0 fails at once.
-- synchronous: how often SQLite syncs the file to disk. Default "full".
export type OpenOptions = {
    read busy_timeout: number?,
    read synchronous: ("normal" | "full")?,
}
-- The checker rejects a literal that leaves out an optional field when the function has a generic pack (#302).
-- The extra shapes let a call pass one option without naming the other. Their cost: in a literal that sets
-- both, the checker accepts a wrong type for one of them. The call then raises an error.
type OpenArgument = OpenOptions | {read busy_timeout: number?} | {read synchronous: ("normal" | "full")?}
-- mode "immediate" takes the write lock at the start, so a read followed by a write cannot fail on the lock upgrade.
export type TransactionOptions = {read mode: ("deferred" | "immediate")?}
-- busy: another connection holds the lock, retry the whole call. locked: a conflict inside one connection or a shared cache.
export type Failure = {read kind: "busy" | "locked", read message: string}
export type Connection = Statements & {
    read transaction: <R...>(Connection, (Transaction) -> (R...), TransactionOptions?) -> (R...),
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

-- 2^53 - 1. A result cell beyond it is an Integer.
local MAX_SAFE_INTEGER = 9007199254740991

local function describe(cell: unknown): string
    if type(cell) == "nil" then
        return "nil. A row has no column with that name or position"
    elseif type(cell) == "table" then
        local value = cell :: {kind: unknown, decimal: unknown}
        if value.kind == "null" then
            return "NULL"
        elseif value.kind == "integer" then
            return `the integer {tostring(value.decimal)}`
        end
    end
    return `a {type(cell)}`
end

local function records(result: Result): {Record}
    local seen: {[string]: boolean} = {}
    for _, name in result.columns do
        if seen[name] then
            error(`sqlite.records: two columns are named "{name}". Give one another name with AS`, 2)
        end
        seen[name] = true
    end
    local list: {Record} = {}
    for index, row in result.rows do
        local record: Record = {}
        for column, name in result.columns do
            record[name] = row[column]
        end
        list[index] = record
    end
    return list
end

local function isNull(value: Value): boolean
    if value == nil then
        error(`sqlite.is_null: expected a cell, got {describe(value)}`, 2)
    end
    return type(value) == "table" and value.kind == "null"
end

local function text(value: Value): string?
    if type(value) == "string" then
        return value
    elseif type(value) == "table" and value.kind == "null" then
        return nil
    end
    error(`sqlite.text: expected a string or NULL, got {describe(value)}`, 2)
end

local function number(value: Value): number?
    if type(value) == "number" then
        return value
    elseif type(value) == "table" and value.kind == "null" then
        return nil
    elseif type(value) == "table" and value.kind == "integer" then
        -- A result has this form only for a large integer. A script can also write a small one with sqlite.integer.
        local small = if string.find(value.decimal, "^[+-]?%d+$") then tonumber(value.decimal) else nil
        if small == nil then
            error(`sqlite.number: "{value.decimal}" is not a whole number`, 2)
        elseif math.abs(small) <= MAX_SAFE_INTEGER then
            return small
        end
        error(`sqlite.number: a number cannot hold {describe(value)} exactly. Read its decimal field`, 2)
    end
    error(`sqlite.number: expected a number or NULL, got {describe(value)}`, 2)
end

local function withOpen<R...>(ctx: Context, path: string, use: (Connection) -> (R...), options: OpenArgument?): (R...)
    check(ctx, "sqlite", "sqlite.with_open", true)
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    -- A provider written before the options existed takes exactly two arguments.
    if options == nil then
        return provider.with_open(path, use)
    end
    return provider.with_open(path, use, options :: OpenOptions)
end

local function withReadOnly<R...>(ctx: Context, path: string, use: (Reader) -> (R...), options: OpenArgument?): (R...)
    check(ctx, "sqlite", "sqlite.with_read_only", true)
    local provider = assert(ctx.sqlite, "host does not provide SQLite (build Fino with --features sqlite)")
    local open = assert(provider.with_read_only, "host does not provide a read-only SQLite opener")
    if options == nil then
        return open(path, use)
    end
    return open(path, use, options :: OpenOptions)
end

local function failure(ctx: Context, err: unknown): Failure?
    check(ctx, "sqlite", "sqlite.failure", true)
    local provider = ctx.sqlite
    local classify = if provider then provider.failure else nil
    return if classify then classify(err) else nil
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
    null = null, integer = integer, records = records, is_null = isNull, text = text, number = number,
    with_open = withOpen, with_snapshot = withSnapshot,
    with_read_only = withReadOnly, with_owned_file = withOwned, failure = failure,
})
