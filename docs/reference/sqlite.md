<!-- Generated from crates/fino/reference/sqlite.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# sqlite

Open, query and change SQLite databases.

```luau
local sqlite = require("@fino/sqlite")
```

This module needs a Fino that was built with the `sqlite` feature.

- [`sqlite.null`](#sqlitenull)
- [`sqlite.integer`](#sqliteinteger)
- [`sqlite.with_open`](#sqlitewith_open)
- [`sqlite.with_snapshot`](#sqlitewith_snapshot)
- [`sqlite.with_read_only`](#sqlitewith_read_only)
- [`sqlite.with_owned_file`](#sqlitewith_owned_file)
- [`sqlite.failure`](#sqlitefailure)
- Types: [`Null`](#type-null), [`Integer`](#type-integer), [`Connection`](#type-connection), [`OpenOptions`](#type-openoptions), [`Statements`](#type-statements), [`Transaction`](#type-transaction), [`TransactionOptions`](#type-transactionoptions), [`Value`](#type-value), [`Result`](#type-result), [`Reader`](#type-reader), [`Failure`](#type-failure)

## sqlite.null

```luau
sqlite.null: Null
```

Not described yet.

## sqlite.integer

```luau
sqlite.integer(decimal: string): Integer
```

Not described yet.

## sqlite.with_open

```luau
sqlite.with_open<R...>(
    ctx: Context,
    path: string,
    use: (Connection) -> R...,
    options: (OpenOptions | {read busy_timeout_ms: number?} | {read synchronous: ("normal" | "full")?})?,
): R...
```

Not described yet.

## sqlite.with_snapshot

```luau
sqlite.with_snapshot<R...>(ctx: Context, path: string, use: (Connection) -> R...): R...
```

Not described yet.

## sqlite.with_read_only

```luau
sqlite.with_read_only<R...>(
    ctx: Context,
    path: string,
    use: (Reader) -> R...,
    options: (OpenOptions | {read busy_timeout_ms: number?} | {read synchronous: ("normal" | "full")?})?,
): R...
```

Not described yet.

## sqlite.with_owned_file

```luau
sqlite.with_owned_file<R...>(
    ctx: Context,
    path: string,
    validate: ((Reader) -> ())?,
    use: (Connection) -> R...,
): R...
```

Not described yet.

## sqlite.failure

```luau
sqlite.failure(ctx: Context, err: unknown): Failure?
```

Not described yet.

## Types

### type Null

Not described yet.

Type name in a script: `sqlite.Null`.

- `read kind: "null"`

### type Integer

Not described yet.

Type name in a script: `sqlite.Integer`.

- `read kind: "integer"`
- `read decimal: string`

### type Connection

Not described yet.

Type name in a script: `sqlite.Connection`.

It also has every member of `Statements`.

- `read Connection:transaction<R...>(arg1: (Transaction) -> R..., arg2: TransactionOptions?): R...`
- `read Connection:user_version(): number`
- `read Connection:journal_mode(): string`
- `read Connection:set_journal_mode(arg1: "delete" | "wal"): ()`

### type OpenOptions

Not described yet.

Type name in a script: `sqlite.OpenOptions`.

- `read busy_timeout_ms: number?`
- `read synchronous: ("normal" | "full")?`

### type Statements

Not described yet.

Type name in a script: `sqlite.Statements`.

- `read Statements:execute(arg1: string, arg2: {Value}?): number`
- `read Statements:query(arg1: string, arg2: {Value}?): Result`

### type Transaction

Not described yet.

Type name in a script: `sqlite.Transaction`.

It also has every member of `Statements`.

- `read Transaction:execute_many(arg1: string, arg2: {{Value}}): number`
- `read Transaction:user_version(): number`
- `read Transaction:set_user_version(arg1: number): ()`

### type TransactionOptions

Not described yet.

Type name in a script: `sqlite.TransactionOptions`.

- `read mode: ("deferred" | "immediate")?`

### type Value

```luau
type Value = Null | Integer | string | number | buffer
```

Not described yet.

Type name in a script: `sqlite.Value`.

### type Result

Not described yet.

Type name in a script: `sqlite.Result`.

- `columns: {string}`
- `rows: {{Value}}`

### type Reader

Not described yet.

Type name in a script: `sqlite.Reader`.

- `read Reader:query(arg1: string, arg2: {Value}?): Result`
- `read Reader:user_version(): number`
- `read Reader:journal_mode(): string`

### type Failure

Not described yet.

Type name in a script: `sqlite.Failure`.

- `read kind: "busy" | "locked"`
- `read message: string`

## Short type names

The signatures on this page write these types out in full.

- `sqlite.Parameters` = `{Value}`
- `sqlite.JournalMode` = `"delete" | "wal"`

## Context types

`ctx` is the first value from `host.arguments(...)`. It satisfies all of these types. A program that embeds Fino can pass a table with only the listed parts.

- `Context`: `ctx.sqlite.with_open`, `ctx.sqlite.with_snapshot`, `ctx.sqlite.with_read_only`, `ctx.sqlite.with_owned_file`, `ctx.sqlite.failure`
