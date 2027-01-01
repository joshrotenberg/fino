//! Scoped SQLite operations for a CLI-opened or host-supplied connection.

#[cfg(unix)]
mod owned;
#[cfg(windows)]
mod private_directory;

use std::{
    cell::Cell,
    str,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

use mlua::{
    AnyUserData, Error, FromLua, Function, Lua, MultiValue, Table, UserData, UserDataFields,
    UserDataMethods, Value,
};
use rusqlite::{
    ErrorCode, OpenFlags, Statement, Transaction, TransactionBehavior,
    config::DbConfig,
    hooks::{AuthAction, AuthContext, Authorization},
    params_from_iter,
    types::{Value as SqlValue, ValueRef},
};

use crate::{InterruptHandle, paths::path_string, scoped_call, seconds};

pub use rusqlite::Connection;

const MAX_EXACT_INTEGER: i64 = (1 << 53) - 1;
const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const BUSY_STEP_LIMIT: u64 = 25;

/// Options for [`with_connection_with_options`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ConnectionOptions {
    busy_timeout: Option<Duration>,
    // Private: a Rust host sets this on its connection before handing it over.
    synchronous: Option<Synchronous>,
}

/// The `synchronous` levels a script may ask for. `off` is not one of them,
/// because a power loss can then corrupt the file.
#[derive(Clone, Copy, Debug)]
enum Synchronous {
    Normal,
    Full,
}

impl ConnectionOptions {
    /// Replace the connection's busy handler with one that waits for a held
    /// lock up to `timeout`, and stops earlier at the active Fino deadline or
    /// on an interrupt. Zero fails at once.
    #[must_use]
    pub fn busy_timeout(mut self, timeout: Duration) -> Self {
        self.busy_timeout = Some(timeout);
        self
    }
}

/// SQLite calls this each time a lock is held elsewhere. `count` restarts at
/// zero for every lock wait, so the budget covers one wait and not the connection.
fn bounded_busy_handler(budget: Duration) -> impl FnMut(i32) -> bool + Send + 'static {
    let mut started = Instant::now();
    move |count| {
        let now = Instant::now();
        if count == 0 {
            started = now;
        }
        let remaining = budget.saturating_sub(now.saturating_duration_since(started));
        if remaining.is_zero() || InterruptHandle::check_active().is_err() {
            return false;
        }
        let step =
            Duration::from_millis(u64::from(count.unsigned_abs()).min(BUSY_STEP_LIMIT - 1) + 1);
        std::thread::sleep(InterruptHandle::bound_wait(step.min(remaining)));
        // A deadline or interrupt that arrived during the sleep ends the wait.
        // The caller reports it through `sql_result`.
        InterruptHandle::check_active().is_ok()
    }
}

struct Database {
    connection: Connection,
    script: Arc<ScriptState>,
    /// The callback of `db:transaction` runs. SQLite's own state is not enough:
    /// it can roll the transaction back while the callback goes on.
    in_transaction: Cell<bool>,
    /// An owned file keeps the journal mode its lock table was built for.
    fixed_journal: bool,
}

impl Database {
    fn new(connection: Connection) -> mlua::Result<Self> {
        Self::with_options(connection, ConnectionOptions::default())
    }

    fn with_options(mut connection: Connection, options: ConnectionOptions) -> mlua::Result<Self> {
        InterruptHandle::check_active()?;
        check_idle(&connection)?;
        // The schema probes below read the file and can meet a held lock.
        if let Some(budget) = options.busy_timeout {
            connection
                .busy_handler(Some(bounded_busy_handler(budget)))
                .map_err(Error::external)?;
        }
        let schemas = {
            let mut statement = sql_result(connection.prepare("PRAGMA database_list"))?;
            let names = sql_result(statement.query_map([], |row| row.get::<_, String>(1)))?;
            sql_result(names.collect::<rusqlite::Result<Vec<_>>>())?
        };
        for schema in schemas {
            let journal: String =
                sql_result(connection.pragma_query_one(Some(&schema), "journal_mode"))?;
            if journal.eq_ignore_ascii_case("off") {
                return Err(Error::runtime(format!(
                    "SQLite schema {schema:?} requires a rollback journal"
                )));
            }
        }
        // Fixed host SQL. The authorizer that refuses script pragmas is set below.
        if let Some(level) = options.synchronous {
            sql_result(connection.execute_batch(match level {
                Synchronous::Normal => "PRAGMA main.synchronous = NORMAL",
                Synchronous::Full => "PRAGMA main.synchronous = FULL",
            }))?;
        }
        connection
            .set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
            .map_err(Error::external)?;

        let script = Arc::new(ScriptState::default());
        let authorizing = Arc::clone(&script);
        connection
            .authorizer(Some(move |context: AuthContext<'_>| {
                if authorizing.allows(&context) {
                    Authorization::Allow
                } else {
                    Authorization::Deny
                }
            }))
            .map_err(Error::external)?;
        let progressing = Arc::clone(&script);
        connection
            .progress_handler(
                1000,
                Some(move || progressing.is_active() && InterruptHandle::check_active().is_err()),
            )
            .map_err(Error::external)?;
        Ok(Self {
            connection,
            script,
            in_transaction: Cell::new(false),
            fixed_journal: false,
        })
    }
}

impl Database {
    /// Refuse the connection itself while the callback of its transaction runs.
    /// A statement there would join the transaction without saying so.
    fn check_idle(&self) -> mlua::Result<()> {
        if self.in_transaction.get() {
            return Err(Error::runtime(format!(
                "SQLite connection has an active transaction. {USE_ARGUMENT}"
            )));
        }
        check_idle(&self.connection)
    }

    /// Begin a transaction. The connection counts as busy until the guard drops.
    fn enter_transaction(&self) -> mlua::Result<InTransaction<'_>> {
        if self.in_transaction.get() {
            return Err(Error::runtime(format!(
                "SQLite transactions cannot be nested on one connection. {USE_ARGUMENT}"
            )));
        }
        check_idle(&self.connection)?;
        self.in_transaction.set(true);
        Ok(InTransaction(&self.in_transaction))
    }
}

const USE_ARGUMENT: &str = "Use the argument of the db:transaction callback, such as tx in db:transaction(function(tx) ... end)";

struct InTransaction<'a>(&'a Cell<bool>);

impl Drop for InTransaction<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// Which SQL the authorizer sees. SQLite calls it when it compiles a
/// statement. The text of a script is compiled in `PREPARING`. What a virtual
/// table compiles for its own use while the script's statement runs comes in
/// `RUNNING`.
#[derive(Default)]
struct ScriptState {
    phase: AtomicU8,
    /// A statement on this connection named `pragma_page_size`. That function
    /// runs `PRAGMA page_size` in the same form as a virtual table does. The
    /// flag stays set, because FTS5 keeps its statements between calls.
    names_page_size: AtomicBool,
}

const HOST: u8 = 0;
const PREPARING: u8 = 1;
const RUNNING: u8 = 2;

impl ScriptState {
    fn is_active(&self) -> bool {
        self.phase.load(Ordering::Relaxed) != HOST
    }

    fn allows(&self, context: &AuthContext<'_>) -> bool {
        if !self.is_active() {
            return true;
        }
        match context.action {
            // FTS5 reads the data version to see whether another connection
            // changed its index. R*Tree, FTS3 and FTS4 read the page size to
            // choose the size of their nodes. Neither read changes anything.
            // They name the schema, which `pragma_data_version` cannot do.
            AuthAction::Pragma {
                pragma_name: name @ ("data_version" | "page_size"),
                pragma_value: None,
            } => {
                context.database_name.is_some()
                    && self.phase.load(Ordering::Relaxed) == RUNNING
                    && (name == "data_version" || !self.names_page_size.load(Ordering::Relaxed))
            }
            AuthAction::Transaction { .. }
            | AuthAction::Savepoint { .. }
            | AuthAction::Attach { .. }
            | AuthAction::Detach { .. }
            | AuthAction::Pragma { .. }
            // For a bound ATTACH filename, SQLite supplies a null argument
            // and rusqlite reports an Unknown action rather than Attach.
            | AuthAction::Unknown { .. } => false,
            // `fts3_tokenizer` takes and returns native addresses.
            AuthAction::Function { function_name } => !["load_extension", "fts3_tokenizer"]
                .iter()
                .any(|refused| function_name.eq_ignore_ascii_case(refused)),
            AuthAction::Read { table_name, .. } => {
                if table_name.eq_ignore_ascii_case("pragma_page_size") {
                    self.names_page_size.store(true, Ordering::Relaxed);
                }
                true
            }
            _ => true,
        }
    }
}

/// Marks a phase of a script's statement until it drops.
struct ScriptStatement<'a>(&'a ScriptState);

impl<'a> ScriptStatement<'a> {
    /// Compile the text of a script.
    fn prepare(script: &'a ScriptState) -> mlua::Result<Self> {
        Self::enter(script, PREPARING)
    }

    /// Run the statement that was compiled last.
    fn run(script: &'a ScriptState) -> mlua::Result<Self> {
        Self::enter(script, RUNNING)
    }

    fn enter(script: &'a ScriptState, phase: u8) -> mlua::Result<Self> {
        InterruptHandle::check_active()?;
        script.phase.store(phase, Ordering::Relaxed);
        Ok(Self(script))
    }
}

impl Drop for ScriptStatement<'_> {
    fn drop(&mut self) {
        self.0.phase.store(HOST, Ordering::Relaxed);
    }
}

impl UserData for Database {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        // A method made by mlua cannot raise a Luau value, so this is a field.
        fields.add_field_function_get("transaction", |lua, _| transaction_function(lua));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("execute", |_, db, (sql, args): (String, Option<Table>)| {
            db.check_idle()?;
            execute(&db.connection, &db.script, &sql, args)
        });
        methods.add_method("query", |lua, db, (sql, args): (String, Option<Table>)| {
            db.check_idle()?;
            query(lua, &db.connection, &db.script, &sql, args, Access::Write)
        });
        methods.add_method("user_version", |_, db, ()| {
            db.check_idle()?;
            user_version(&db.connection)
        });
        methods.add_method("journal_mode", |_, db, ()| {
            db.check_idle()?;
            journal_mode(&db.connection)
        });
        methods.add_method("set_journal_mode", |_, db, mode: Value| {
            db.check_idle()?;
            if db.fixed_journal {
                return Err(Error::runtime(
                    "SQLite journal mode is fixed on an owned file",
                ));
            }
            set_journal_mode(&db.connection, &mode)
        });
    }
}

fn transaction_function(lua: &Lua) -> mlua::Result<Function> {
    const NAME: &str = "fino.sqlite.transaction";
    if let Some(function) = lua.named_registry_value::<Option<Function>>(NAME)? {
        return Ok(function);
    }
    let function = scoped_call::function(lua, |lua, args: MultiValue| {
        let mut args = args.into_iter();
        let db = args.next();
        let mut next = || args.next().unwrap_or(Value::Nil);
        let (callback, options) = (next(), next());
        let Some(Value::UserData(db)) = db else {
            let from = db.as_ref().map_or("missing argument", Value::type_name);
            return Err(bad_transaction_argument(
                1,
                Error::FromLuaConversionError {
                    from,
                    to: "userdata".to_owned(),
                    message: db.map(|_| "expected userdata of type 'Database'".to_owned()),
                },
            ));
        };
        let callback = Function::from_lua(callback, lua)
            .map_err(|error| bad_transaction_argument(2, error))?;
        let options =
            FromLua::from_lua(options, lua).map_err(|error| bad_transaction_argument(3, error))?;
        // The callback can reach this connection again, so a shared borrow must
        // do. `Database::enter_transaction` refuses a second transaction.
        db.borrow_scoped(|db| transaction(lua, db, callback, options))
            .map_err(|error| bad_transaction_argument(1, error))?
    })?;
    lua.set_named_registry_value(NAME, &function)?;
    Ok(function)
}

/// The error mlua reports for a wrong argument of a userdata method.
fn bad_transaction_argument(pos: usize, cause: Error) -> Error {
    Error::BadArgument {
        to: Some("Database.transaction".to_owned()),
        pos,
        name: (pos == 1).then(|| "self".to_owned()),
        cause: cause.into(),
    }
}

fn transaction(
    lua: &Lua,
    db: &Database,
    callback: Function,
    options: Option<Table>,
) -> mlua::Result<MultiValue> {
    InterruptHandle::check_active()?;
    let _active = db.enter_transaction()?;
    // Without a mode a Rust host keeps the default it set on its connection.
    let tx = sql_result(match transaction_mode(options)? {
        Some(behavior) => Transaction::new_unchecked(&db.connection, behavior),
        None => db.connection.unchecked_transaction(),
    })?;
    let result = lua.scope(|scope| {
        let methods = lua.create_table()?;
        methods.raw_set(
            "execute",
            scope.create_function(|_, (_, sql, args): (Value, String, Option<Table>)| {
                check_transaction(&tx)?;
                execute(&tx, &db.script, &sql, args)
            })?,
        )?;
        methods.raw_set(
            "execute_many",
            scope.create_function(|_, (_, sql, rows): (Value, String, Table)| {
                check_transaction(&tx)?;
                execute_many(&tx, &db.script, &sql, rows)
            })?,
        )?;
        methods.raw_set(
            "query",
            scope.create_function(|lua, (_, sql, args): (Value, String, Option<Table>)| {
                check_transaction(&tx)?;
                query(lua, &tx, &db.script, &sql, args, Access::Write)
            })?,
        )?;
        methods.raw_set(
            "user_version",
            scope.create_function(|_, _: Value| {
                check_transaction(&tx)?;
                user_version(&tx)
            })?,
        )?;
        methods.raw_set(
            "set_user_version",
            scope.create_function(|_, (_, version): (Value, Value)| {
                check_transaction(&tx)?;
                set_user_version(&tx, &version)
            })?,
        )?;
        methods.set_readonly(true);
        scoped_call::call::<MultiValue>(lua, &callback, methods)
    });
    let value = result?;
    InterruptHandle::check_active()?;
    check_transaction(&tx)?;
    sql_result(tx.commit())?;
    Ok(value)
}

fn check_idle(connection: &Connection) -> mlua::Result<()> {
    if !connection.is_autocommit() {
        return Err(Error::runtime(
            "SQLite connection has an active transaction",
        ));
    }
    Ok(())
}

fn check_transaction(connection: &Connection) -> mlua::Result<()> {
    if connection.is_autocommit() {
        return Err(Error::runtime("SQLite already rolled back the transaction"));
    }
    Ok(())
}

fn sql_result<T>(result: rusqlite::Result<T>) -> mlua::Result<T> {
    if result.is_err() {
        InterruptHandle::check_active()?;
    }
    result.map_err(Error::external)
}

// The functions below run fixed host SQL with the script flag clear, so the
// authorizer that refuses every script PRAGMA does not apply. No script text
// reaches these statements. Each names `main`, because an unqualified
// journal-mode change also applies to attached databases.

fn user_version(connection: &Connection) -> mlua::Result<i32> {
    InterruptHandle::check_active()?;
    sql_result(connection.query_row("PRAGMA main.user_version", [], |row| row.get(0)))
}

fn set_user_version(connection: &Connection, version: &Value) -> mlua::Result<()> {
    InterruptHandle::check_active()?;
    let version = match *version {
        Value::Integer(n) => i32::try_from(n).ok(),
        Value::Number(n)
            if n.fract() == 0.0 && n >= f64::from(i32::MIN) && n <= f64::from(i32::MAX) =>
        {
            Some(n as i32)
        }
        _ => None,
    }
    .ok_or_else(|| {
        Error::runtime("SQLite user_version must be a whole number from -2147483648 to 2147483647")
    })?;
    // A pragma value cannot be a bound parameter. This one is a checked integer.
    sql_result(connection.execute_batch(&format!("PRAGMA main.user_version = {version}")))
}

fn journal_mode(connection: &Connection) -> mlua::Result<String> {
    InterruptHandle::check_active()?;
    let mode: String =
        sql_result(connection.query_row("PRAGMA main.journal_mode", [], |row| row.get(0)))?;
    Ok(mode.to_ascii_lowercase())
}

fn set_journal_mode(connection: &Connection, mode: &Value) -> mlua::Result<()> {
    InterruptHandle::check_active()?;
    // Both modes keep rollback and crash recovery. "off" has no rollback and
    // "memory" can corrupt the file when a commit is interrupted.
    let (wanted, sql) = match mode {
        Value::String(mode) if mode == "delete" => ("delete", "PRAGMA main.journal_mode = DELETE"),
        Value::String(mode) if mode == "wal" => ("wal", "PRAGMA main.journal_mode = WAL"),
        _ => {
            return Err(Error::runtime(
                "SQLite journal mode must be \"delete\" or \"wal\"",
            ));
        }
    };
    let mut statement = sql_result(connection.prepare(sql))?;
    let mut rows = sql_result(statement.query([]))?;
    // Step to completion before trusting the reported mode: the first row can
    // arrive before SQLite reports that the switch failed.
    let mut reported = None;
    while let Some(row) = sql_result(rows.next())? {
        reported = Some(sql_result(row.get::<_, String>(0))?.to_ascii_lowercase());
    }
    match reported.as_deref() {
        Some(mode) if mode == wanted => Ok(()),
        Some(mode) => Err(Error::runtime(format!(
            "SQLite journal mode is {mode:?}, not {wanted:?}"
        ))),
        None => Err(Error::runtime("SQLite reported no journal mode")),
    }
}

fn check_options(options: &Table, operation: &str, known: &[&str]) -> mlua::Result<()> {
    for pair in options.pairs::<Value, Value>() {
        let (key, _) = pair?;
        let name = match &key {
            Value::String(name) => name.to_string_lossy(),
            other => format!("of type {}", other.type_name()),
        };
        if !known.contains(&name.as_str()) {
            return Err(Error::runtime(format!(
                "{operation}: unknown option {name}"
            )));
        }
    }
    Ok(())
}

fn open_options(options: Option<Table>, operation: &str) -> mlua::Result<ConnectionOptions> {
    let defaults = ConnectionOptions::default().busy_timeout(DEFAULT_BUSY_TIMEOUT);
    let Some(options) = options else {
        return Ok(defaults);
    };
    if !options.raw_get::<Value>("busy_timeout_ms")?.is_nil() {
        return Err(Error::runtime(format!(
            "{operation}: busy_timeout_ms was replaced by busy_timeout, in seconds"
        )));
    }
    check_options(&options, operation, &["busy_timeout", "synchronous"])?;
    let synchronous = match options.raw_get::<Value>("synchronous")? {
        Value::Nil => None,
        Value::String(level) if level == "normal" => Some(Synchronous::Normal),
        Value::String(level) if level == "full" => Some(Synchronous::Full),
        _ => {
            return Err(Error::runtime(format!(
                "{operation}: synchronous must be \"normal\" or \"full\""
            )));
        }
    };
    let defaults = ConnectionOptions {
        synchronous,
        ..defaults
    };
    // The host deadline still bounds a very long wait.
    match options.raw_get::<Value>("busy_timeout")? {
        Value::Nil => Ok(defaults),
        value => seconds::zero_or_more(&value)
            .map(|timeout| defaults.busy_timeout(timeout))
            .ok_or_else(|| {
                Error::runtime(format!(
                    "{operation}: busy_timeout must be a finite number of seconds, zero or greater"
                ))
            }),
    }
}

fn transaction_mode(options: Option<Table>) -> mlua::Result<Option<TransactionBehavior>> {
    let Some(options) = options else {
        return Ok(None);
    };
    check_options(&options, "db:transaction", &["mode"])?;
    match options.raw_get::<Value>("mode")? {
        Value::Nil => Ok(None),
        Value::String(mode) if mode == "deferred" => Ok(Some(TransactionBehavior::Deferred)),
        Value::String(mode) if mode == "immediate" => Ok(Some(TransactionBehavior::Immediate)),
        _ => Err(Error::runtime(
            "db:transaction: mode must be \"deferred\" or \"immediate\"",
        )),
    }
}

/// Classify a caught error as a SQLite lock failure, by the primary result
/// code. `busy`: another connection holds the lock, and retrying the whole
/// call is reasonable. `locked`: a conflict inside one connection or between
/// shared-cache connections. Any other value returns `nil`.
pub fn failure(lua: &Lua, value: Value) -> mlua::Result<Option<Table>> {
    let Value::Error(error) = value else {
        return Ok(None);
    };
    let Some(cause) = error.downcast_ref::<rusqlite::Error>() else {
        return Ok(None);
    };
    let kind = match cause.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy) => "busy",
        Some(ErrorCode::DatabaseLocked) => "locked",
        _ => return Ok(None),
    };
    let details =
        lua.create_table_from([("kind", kind.to_owned()), ("message", cause.to_string())])?;
    details.set_readonly(true);
    Ok(Some(details))
}

/// Check a statement and return its first keyword.
fn check_statement(mut sql: &str) -> mlua::Result<&str> {
    // SQLite's authorizer skips the private ATTACH inside VACUUM. Its keyword
    // can only occur at the start of an executable statement.
    loop {
        sql = sql
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || matches!(c, ';' | '\u{feff}'));
        if let Some(comment) = sql.strip_prefix("--") {
            sql = comment.split_once('\n').map_or("", |(_, tail)| tail);
        } else if let Some(comment) = sql.strip_prefix("/*") {
            sql = comment.split_once("*/").map_or("", |(_, tail)| tail);
        } else {
            break;
        }
    }
    let keyword = sql
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or_default();
    if keyword.eq_ignore_ascii_case("VACUUM") {
        return Err(Error::runtime("SQLite VACUUM is reserved for the host"));
    }
    Ok(keyword)
}

/// Whether SQLite counts the rows of a statement without results that starts
/// with this keyword. After any other statement, `sqlite3_changes` returns the
/// count of an earlier one.
fn counts_rows(keyword: &str) -> bool {
    ["INSERT", "REPLACE", "UPDATE", "DELETE", "WITH"]
        .iter()
        .any(|counted| keyword.eq_ignore_ascii_case(counted))
}

fn prepare_execute<'a>(
    connection: &'a Connection,
    script: &ScriptState,
    sql: &str,
) -> mlua::Result<Statement<'a>> {
    let _guard = ScriptStatement::prepare(script)?;
    check_statement(sql)?;
    let statement = sql_result(connection.prepare(sql))?;
    if statement.column_count() != 0 {
        return Err(Error::runtime(
            "SQLite execute requires a statement without results",
        ));
    }
    Ok(statement)
}

fn execute_bound(statement: &mut Statement<'_>, args: Option<Table>) -> mlua::Result<usize> {
    let params = parameters(args, statement.parameter_count())?;
    sql_result(statement.execute(params_from_iter(params)))
}

fn execute(
    connection: &Connection,
    script: &ScriptState,
    sql: &str,
    args: Option<Table>,
) -> mlua::Result<usize> {
    let mut statement = prepare_execute(connection, script, sql)?;
    let _guard = ScriptStatement::run(script)?;
    let changed = execute_bound(&mut statement, args)?;
    Ok(if counts_rows(check_statement(sql)?) {
        changed
    } else {
        0
    })
}

fn execute_many(
    connection: &Connection,
    script: &ScriptState,
    sql: &str,
    rows: Table,
) -> mlua::Result<u64> {
    let invalid =
        || Error::runtime("SQLite execute_many expects a dense array of parameter arrays");
    let count = rows.raw_len();
    check_array_keys(&rows, count, invalid)?;

    let mut statement = prepare_execute(connection, script, sql)?;
    let _guard = ScriptStatement::run(script)?;
    // SQLite leaves its per-statement DML count unchanged after a statement
    // such as CREATE INDEX. The connection total gives this batch its own count.
    let before = connection.total_changes();
    for index in 1..=count {
        InterruptHandle::check_active()?;
        let Value::Table(row) = rows.raw_get::<Value>(index)? else {
            return Err(invalid());
        };
        execute_bound(&mut statement, Some(row))?;
    }
    connection
        .total_changes()
        .checked_sub(before)
        .ok_or_else(|| Error::runtime("SQLite execute_many row count overflow"))
}

/// Whether a query may be a statement that writes and returns rows.
#[derive(Clone, Copy, PartialEq)]
enum Access {
    Read,
    Write,
}

/// Makes one writing statement take effect completely or not at all. Dropping
/// it without `commit` undoes what the statement changed.
///
/// SQLite makes every change of a statement with RETURNING at its first step,
/// before it returns a row. A failure while Fino reads the rows would otherwise
/// leave the changes in place.
///
/// Its SQL is the host's, so it runs while the script flag is clear.
enum StatementWrite<'a> {
    /// The statement's own transaction.
    Whole(Transaction<'a>),
    /// Part of the transaction that the script opened.
    Nested(Savepoint<'a>),
}

struct Savepoint<'a> {
    connection: &'a Connection,
    released: bool,
}

impl Drop for Savepoint<'_> {
    fn drop(&mut self) {
        // Some errors already rolled back the script's whole transaction.
        if self.released || self.connection.is_autocommit() {
            return;
        }
        let undone = self
            .connection
            .execute_batch("ROLLBACK TO fino_statement; RELEASE fino_statement");
        if undone.is_err() {
            // The script must not commit half a statement. Its transaction
            // reports the rollback at its next use.
            let _ = self.connection.execute_batch("ROLLBACK");
        }
    }
}

impl<'a> StatementWrite<'a> {
    fn begin(connection: &'a Connection) -> mlua::Result<Self> {
        InterruptHandle::check_active()?;
        if connection.is_autocommit() {
            let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Deferred);
            return sql_result(transaction).map(Self::Whole);
        }
        sql_result(connection.execute_batch("SAVEPOINT fino_statement"))?;
        Ok(Self::Nested(Savepoint {
            connection,
            released: false,
        }))
    }

    fn commit(self) -> mlua::Result<()> {
        InterruptHandle::check_active()?;
        match self {
            Self::Whole(transaction) => sql_result(transaction.commit()),
            Self::Nested(mut savepoint) => {
                sql_result(savepoint.connection.execute_batch("RELEASE fino_statement"))?;
                savepoint.released = true;
                Ok(())
            }
        }
    }
}

fn query(
    lua: &Lua,
    connection: &Connection,
    script: &ScriptState,
    sql: &str,
    args: Option<Table>,
    access: Access,
) -> mlua::Result<Table> {
    let mut statement = {
        let _guard = ScriptStatement::prepare(script)?;
        check_statement(sql)?;
        sql_result(connection.prepare(sql))?
    };
    let writes = !statement.readonly();
    if writes && access == Access::Read {
        return Err(Error::runtime(
            "SQLite query requires a read-only statement with results on a read-only connection",
        ));
    }
    if statement.column_count() == 0 {
        return Err(Error::runtime(
            "SQLite query requires a read-only statement with results, or a write with RETURNING. \
             Use execute for a statement without results",
        ));
    }
    let params = parameters(args, statement.parameter_count())?;
    let write = writes
        .then(|| StatementWrite::begin(connection))
        .transpose()?;
    let result = {
        let _guard = ScriptStatement::run(script)?;
        read_rows(lua, &mut statement, params)?
    };
    if let Some(write) = write {
        write.commit()?;
    }
    Ok(result)
}

/// Run the statement to its end. Its cursor is closed when this returns.
fn read_rows(
    lua: &Lua,
    statement: &mut Statement<'_>,
    params: Vec<SqlValue>,
) -> mlua::Result<Table> {
    let width = statement.column_count();
    let columns = lua.create_sequence_from(statement.column_names())?;
    let rows = lua.create_table()?;
    let mut cursor = sql_result(statement.query(params_from_iter(params)))?;
    let mut index = 1;
    while let Some(row) = sql_result(cursor.next())? {
        InterruptHandle::check_active()?;
        let entry = lua.create_table_with_capacity(width, 0)?;
        for column in 0..width {
            entry.raw_set(column + 1, decode(lua, sql_result(row.get_ref(column))?)?)?;
        }
        rows.raw_set(index, entry)?;
        index += 1;
    }
    lua.create_table_from([("columns", columns), ("rows", rows)])
}

fn check_array_keys(table: &Table, count: usize, invalid: impl Fn() -> Error) -> mlua::Result<()> {
    if table.raw_len() != count {
        return Err(invalid());
    }
    for key in table.pairs::<Value, Value>() {
        let (key, _) = key?;
        if !matches!(key, Value::Integer(index) if index > 0 && index as u64 <= count as u64) {
            return Err(invalid());
        }
    }
    Ok(())
}

fn parameters(table: Option<Table>, count: usize) -> mlua::Result<Vec<SqlValue>> {
    let bad = || Error::runtime(format!("expected {count} positional SQLite parameters"));
    let Some(table) = table else {
        return if count == 0 {
            Ok(Vec::new())
        } else {
            Err(bad())
        };
    };
    check_array_keys(&table, count, bad)?;
    (1..=count)
        .map(|index| {
            let value = table.raw_get::<Value>(index)?;
            if value.is_nil() {
                return Err(bad());
            }
            encode(index, value)
        })
        .collect()
}

fn encode(index: usize, value: Value) -> mlua::Result<SqlValue> {
    let invalid =
        |reason: &str| Error::runtime(format!("invalid SQLite parameter {index}: {reason}"));
    let value = match value {
        Value::Integer(value) => SqlValue::Integer(value),
        Value::Number(value) if value.is_finite() => {
            if value.abs() <= MAX_EXACT_INTEGER as f64 && value.fract() == 0.0 {
                SqlValue::Integer(value as i64)
            } else {
                SqlValue::Real(value)
            }
        }
        Value::Number(value) => return Err(invalid(&format!("non-finite number {value}"))),
        Value::String(value) => SqlValue::Text(
            value
                .to_str()
                .map_err(|_| invalid("text must be valid UTF-8"))?
                .to_string(),
        ),
        Value::Buffer(value) => SqlValue::Blob(value.to_vec()),
        Value::Table(value) => {
            let field = |name: &str| {
                value
                    .raw_get::<String>(name)
                    .map_err(|err| invalid(&format!("{name}: {err}")))
            };
            match field("kind")?.as_str() {
                "null" => SqlValue::Null,
                "integer" => SqlValue::Integer(
                    field("decimal")?
                        .parse()
                        .map_err(|_| invalid("integer must be a signed 64-bit decimal"))?,
                ),
                _ => return Err(invalid("expected kind 'null' or 'integer'")),
            }
        }
        other => return Err(invalid(&format!("unsupported type {}", other.type_name()))),
    };
    Ok(value)
}

fn decode(lua: &Lua, value: ValueRef<'_>) -> mlua::Result<Value> {
    Ok(match value {
        ValueRef::Null => {
            let slot = lua.create_table_from([("kind", "null")])?;
            slot.set_readonly(true);
            Value::Table(slot)
        }
        ValueRef::Integer(n) if (-MAX_EXACT_INTEGER..=MAX_EXACT_INTEGER).contains(&n) => {
            Value::Number(n as f64)
        }
        ValueRef::Integer(n) => {
            let slot = lua
                .create_table_from([("kind", "integer".to_owned()), ("decimal", n.to_string())])?;
            slot.set_readonly(true);
            Value::Table(slot)
        }
        ValueRef::Real(n) => Value::Number(n),
        ValueRef::Text(bytes) => {
            Value::String(lua.create_string(str::from_utf8(bytes).map_err(Error::external)?)?)
        }
        ValueRef::Blob(bytes) => Value::Buffer(lua.create_buffer(bytes)?),
    })
}

/// Consume a host-supplied connection and expose it for one synchronous call.
/// Fino replaces the connection's authorizer and progress hooks. The
/// connection closes when the scope ends, and escaped Lua handles expire.
/// The connection keeps its busy handler, so its lock waits are not bounded
/// by the Fino deadline. Use [`with_connection_with_options`] for that.
pub fn with_connection<R>(
    lua: &Lua,
    connection: Connection,
    use_connection: impl FnOnce(AnyUserData) -> mlua::Result<R>,
) -> mlua::Result<R> {
    with_connection_with_options(
        lua,
        connection,
        ConnectionOptions::default(),
        use_connection,
    )
}

/// [`with_connection`] with opt-in settings. A busy timeout replaces the
/// connection's busy handler with one bounded by the active Fino deadline.
pub fn with_connection_with_options<R>(
    lua: &Lua,
    connection: Connection,
    options: ConnectionOptions,
    use_connection: impl FnOnce(AnyUserData) -> mlua::Result<R>,
) -> mlua::Result<R> {
    let mut database = Database::with_options(connection, options)?;
    lua.scope(|scope| use_connection(scope.create_userdata_ref_mut(&mut database)?))
}

fn with_reader(
    lua: &Lua,
    connection: Connection,
    options: ConnectionOptions,
    callback: Function,
) -> mlua::Result<MultiValue> {
    let db = Database::with_options(connection, options)?;
    lua.scope(|scope| {
        let reader = lua.create_table()?;
        reader.raw_set(
            "query",
            scope.create_function(|lua, (_, sql, args): (Table, String, Option<Table>)| {
                query(lua, &db.connection, &db.script, &sql, args, Access::Read)
            })?,
        )?;
        reader.raw_set(
            "user_version",
            scope.create_function(|_, _: Value| user_version(&db.connection))?,
        )?;
        reader.raw_set(
            "journal_mode",
            scope.create_function(|_, _: Value| journal_mode(&db.connection))?,
        )?;
        reader.set_readonly(true);
        scoped_call::call::<MultiValue>(lua, &callback, reader)
    })
}

/// A restarted backup can return More indefinitely while recopying the same prefix.
struct BackupProgress {
    furthest: i32,
    advanced: Instant,
}

impl BackupProgress {
    fn wait(&mut self) -> mlua::Result<()> {
        self.observe(0, Instant::now())?;
        std::thread::sleep(InterruptHandle::bound_wait(Duration::from_millis(10)));
        Ok(())
    }

    fn observe(&mut self, copied: i32, now: Instant) -> mlua::Result<()> {
        InterruptHandle::check_active()?;
        if copied > self.furthest {
            self.furthest = copied;
            self.advanced = now;
        } else if now.duration_since(self.advanced) >= Duration::from_secs(5) {
            return Err(Error::runtime("SQLite snapshot made no forward progress"));
        }
        Ok(())
    }
}

#[cfg(unix)]
fn trusted_temp_directory(directory: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let user = rustix::process::geteuid().as_raw();
    directory.ancestors().all(|ancestor| {
        std::fs::symlink_metadata(ancestor).is_ok_and(|meta| {
            meta.is_dir()
                && (meta.uid() == user || meta.uid() == 0)
                && (meta.mode() & 0o022 == 0 || meta.mode() & 0o1000 != 0)
        })
    })
}

#[cfg(unix)]
fn snapshot_destination_in(
    directories: impl Iterator<Item = std::path::PathBuf>,
) -> std::io::Result<(Connection, tempfile::TempDir)> {
    use std::os::unix::fs::PermissionsExt;
    let mut private = tempfile::Builder::new();
    private.permissions(std::fs::Permissions::from_mode(0o700));
    for directory in directories {
        // Use the canonical parent both for inspection and for the later SQLite open.
        let Ok(directory) = directory.canonicalize() else {
            continue;
        };
        if trusted_temp_directory(&directory)
            && let Ok(workspace) = private.tempdir_in(directory)
            // Establish owner access even when the caller masks owner execute.
            && std::fs::set_permissions(workspace.path(), std::fs::Permissions::from_mode(0o700)).is_ok()
            && let Ok(connection) = Connection::open(workspace.path().join("snapshot.db"))
        {
            return Ok((connection, workspace));
        }
    }
    Err(std::io::Error::other(
        "no suitable writable SQLite temporary directory for the snapshot",
    ))
}

/// SQLite creates the database and its sidecars in the private directory and they
/// inherit its access control list.
#[cfg(windows)]
fn snapshot_destination_in(
    parent: &std::path::Path,
) -> std::io::Result<(Connection, private_directory::PrivateDirectory)> {
    let workspace = private_directory::PrivateDirectory::create_in(parent)?;
    let connection = Connection::open_with_flags_and_vfs(
        workspace.path().join("snapshot.db"),
        OpenFlags::default(),
        // The default file system layer limits the path to 1040 bytes.
        c"win32-longpath",
    )
    .map_err(std::io::Error::other)?;
    // SQLite puts the files for large sorts and temporary tables directly in the
    // temporary directory, where they inherit its permissions. Keep that data in
    // memory. Scripts cannot run a PRAGMA to change this.
    connection
        .pragma_update(None, "temp_store", "MEMORY")
        .map_err(std::io::Error::other)?;
    Ok((connection, workspace))
}

/// The second value removes the workspace on drop. Drop the connection first.
fn snapshot_destination() -> std::io::Result<(Connection, impl Sized)> {
    #[cfg(unix)]
    {
        // Match the default Unix SQLite VFS search order while creating a real,
        // exclusively named file regardless of the compile-time TEMP_STORE setting.
        use std::path::PathBuf;
        let configured = ["SQLITE_TMPDIR", "TMPDIR"]
            .into_iter()
            .filter_map(std::env::var_os)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let defaults = ["/var/tmp", "/usr/tmp", "/tmp"].map(PathBuf::from);
        snapshot_destination_in(configured.chain(defaults))
    }
    #[cfg(windows)]
    {
        snapshot_destination_in(&std::env::temp_dir())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let workspace = tempfile::tempdir()?;
        let connection = Connection::open(workspace.path().join("snapshot.db"))
            .map_err(std::io::Error::other)?;
        Ok((connection, workspace))
    }
}

/// Copy in page-sized steps. SQLite releases its source lock after each step and
/// reconciles intervening commits. The caller owns the temporary destination until its connection closes.
fn snapshot(path: &str, mut copy: Connection) -> mlua::Result<Connection> {
    use rusqlite::backup::{Backup, StepResult};

    InterruptHandle::check_active()?;
    let source = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(Error::external)?;
    // Poll lock contention ourselves so a native busy handler cannot mask a host deadline.
    source
        .busy_timeout(Duration::ZERO)
        .map_err(Error::external)?;
    source
        .set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
        .map_err(Error::external)?;
    copy.busy_timeout(Duration::ZERO).map_err(Error::external)?;
    let mut progress = BackupProgress {
        furthest: 0,
        advanced: Instant::now(),
    };
    'retry: loop {
        let backup = Backup::new(&source, &mut copy).map_err(Error::external)?;
        loop {
            InterruptHandle::check_active()?;
            match backup.step(64) {
                Ok(StepResult::Done) => break 'retry,
                Ok(StepResult::More) => {
                    let step = backup.progress();
                    progress.observe(step.pagecount - step.remaining, Instant::now())?;
                    std::thread::yield_now();
                }
                Ok(StepResult::Busy | StepResult::Locked) => {
                    progress.wait()?;
                }
                Err(error)
                    if matches!(
                        error.sqlite_error_code(),
                        Some(
                            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                        )
                    ) =>
                {
                    // SQLite retains extended failures such as BUSY_RECOVERY on this handle.
                    drop(backup);
                    progress.wait()?;
                    continue 'retry;
                }
                Err(error) => return sql_result(Err(error)),
                Ok(_) => return Err(Error::runtime("unexpected SQLite backup step result")),
            }
        }
    }
    Ok(copy)
}

/// Grant SQLite's scoped file and memory opener in a caller-owned context.
pub fn install(lua: &Lua, ctx: &Table) -> mlua::Result<()> {
    let provider = lua.create_table()?;
    let writable = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE;
    for (method, flags) in [
        ("with_open", writable),
        ("with_read_only", OpenFlags::SQLITE_OPEN_READ_ONLY),
    ] {
        provider.raw_set(
            method,
            scoped_call::function(
                lua,
                move |lua, (path, callback, options): (Value, Function, Option<Table>)| {
                    InterruptHandle::check_active()?;
                    let operation = if method == "with_open" {
                        "sqlite.with_open"
                    } else {
                        "sqlite.with_read_only"
                    };
                    let path = path_string(&path, operation)?;
                    if path.is_empty() || path.starts_with("file:") {
                        return Err(Error::runtime("SQLite opener expects a path or :memory:"));
                    }
                    let options = open_options(options, operation)?;
                    let connection = Connection::open_with_flags(
                        &*path,
                        flags | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                    )
                    .map_err(Error::external)?;
                    if flags.contains(OpenFlags::SQLITE_OPEN_READ_ONLY) {
                        return with_reader(lua, connection, options, callback);
                    }
                    with_connection_with_options(lua, connection, options, |db| {
                        scoped_call::call::<MultiValue>(lua, &callback, db)
                    })
                },
            )?,
        )?;
    }
    #[cfg(unix)]
    provider.raw_set(
        "with_owned_file",
        scoped_call::function(
            lua,
            |lua, (path, validate, callback): (Value, Option<Function>, Function)| {
                InterruptHandle::check_active()?;
                let path = path_string(&path, "sqlite.with_owned_file")?;
                if path.is_empty() || path.starts_with("file:") || path == ":memory:" {
                    return Err(Error::runtime("expected a durable SQLite journal path"));
                }
                owned::with_owned(lua, std::path::Path::new(&*path), validate, callback)
            },
        )?,
    )?;
    provider.raw_set(
        "with_snapshot",
        scoped_call::function(lua, |lua, (path, callback): (Value, Function)| {
            let path = path_string(&path, "sqlite.with_snapshot")?;
            if path.is_empty() || path.starts_with("file:") || path == ":memory:" {
                return Err(Error::runtime(
                    "SQLite snapshot expects an existing database file",
                ));
            }
            // A named file stays disk-backed even with SQLITE_TEMP_STORE=3.
            let (destination, _workspace) = snapshot_destination().map_err(Error::external)?;
            let copy = snapshot(&path, destination)?;
            with_connection(lua, copy, |db| {
                InterruptHandle::check_active()?;
                scoped_call::call::<MultiValue>(lua, &callback, db)
            })
        })?,
    )?;
    provider.raw_set("failure", lua.create_function(failure)?)?;
    provider.set_readonly(true);
    ctx.raw_set("sqlite", provider)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    #[cfg(unix)]
    #[test]
    fn snapshot_uses_the_first_available_directory_and_errors_on_exhaustion() -> std::io::Result<()>
    {
        let first = tempfile::tempdir_in("/tmp")?;
        let second = tempfile::tempdir_in("/tmp")?;
        let missing = first.path().join("does-not-exist");
        for (preferred, expected) in [(first.path(), first.path()), (&missing, second.path())] {
            let (_database, directory) = snapshot_destination_in(
                [preferred.to_owned(), second.path().to_owned()].into_iter(),
            )?;
            assert_eq!(
                directory.path().parent(),
                Some(expected.canonicalize()?.as_path())
            );
        }
        use std::os::unix::fs::PermissionsExt;
        let shared = first.path().join("shared");
        let nested = shared.join("private");
        std::fs::create_dir_all(&nested)?;
        std::fs::set_permissions(&nested, std::fs::Permissions::from_mode(0o700))?;
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777))?;
        let (_database, chosen) = snapshot_destination_in(
            [shared.clone(), nested.clone(), second.path().to_owned()].into_iter(),
        )?;
        assert_eq!(
            chosen.path().parent(),
            Some(second.path().canonicalize()?.as_path())
        );
        assert!(snapshot_destination_in([nested].into_iter()).is_err());
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o1777))?;
        let (_database, chosen) = snapshot_destination_in([shared.clone()].into_iter())?;
        assert_eq!(
            std::fs::metadata(chosen.path())?.permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            chosen.path().parent(),
            Some(shared.canonicalize()?.as_path())
        );
        assert!(snapshot_destination_in([missing].into_iter()).is_err());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn snapshot_accepts_a_parent_beyond_the_usual_path_limit()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        // Longer than MAX_PATH and than the limit of SQLite's default layer.
        let parent = root
            .path()
            .canonicalize()?
            .join(["d".repeat(200).as_str(); 6].join("\\"));
        std::fs::create_dir_all(&parent)?;
        for mode in ["DELETE", "WAL"] {
            let (database, workspace) = snapshot_destination_in(&parent)?;
            database.query_row(&format!("PRAGMA journal_mode={mode}"), [], |_| Ok(()))?;
            database.execute_batch("CREATE TABLE data(i); INSERT INTO data VALUES(1)")?;
            assert!(workspace.path().join("snapshot.db").exists());
            drop(database);
            drop(workspace);
            assert_eq!(std::fs::read_dir(&parent)?.count(), 0, "{mode}");
        }
        Ok(())
    }

    /// Runs a script against the provider with a function that reads the
    /// setting on the connection the script holds. Script SQL cannot read it.
    fn with_level_probe(script: &str, path: &std::path::Path) -> mlua::Result<()> {
        let lua = Lua::new();
        let ctx = lua.create_table()?;
        install(&lua, &ctx)?;
        let level = lua.create_function(|_, db: AnyUserData| {
            db.borrow_scoped::<Database, _>(|db| {
                sql_result(
                    db.connection
                        .query_row("PRAGMA main.synchronous", [], |row| row.get::<_, i64>(0)),
                )
            })?
        })?;
        lua.load(script)
            .call::<()>((ctx, path.to_str().unwrap(), level))
    }

    #[test]
    fn synchronous_is_full_by_default_and_follows_the_open_option()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        with_level_probe(
            r#"
            local ctx, path, level = ...
            local NORMAL, FULL = 1, 2
            local cases = {
                {nil, FULL}, {{}, FULL}, {{busy_timeout = 0.01}, FULL},
                {{synchronous = "normal"}, NORMAL}, {{synchronous = "full"}, FULL},
                {{synchronous = "normal", busy_timeout = 0.01}, NORMAL},
            }
            for _, mode in {"delete", "wal"} do
                for index, case in cases do
                    ctx.sqlite.with_open(path, function(db)
                        db:set_journal_mode(mode)
                        db:transaction(function(tx) tx:set_user_version(index) end)
                        assert(level(db) == case[2], `{mode} case {index}: {level(db)}`)
                    end, case[1])
                end
            end
            -- The setting belongs to the connection. The file does not keep it.
            ctx.sqlite.with_open(path, function(db) assert(level(db) == FULL) end)
            ctx.sqlite.with_open(":memory:", function(db) assert(level(db) == NORMAL) end, {synchronous = "normal"})
            ctx.sqlite.with_read_only(path, function(db) assert(db:user_version() == 6) end, {synchronous = "normal"})
        "#,
            &root.path().join("level.sqlite3"),
        )?;
        Ok(())
    }

    #[test]
    fn script_sql_cannot_read_or_change_synchronous() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        with_level_probe(
            r#"
            local ctx, path, level = ...
            local refused = {
                "PRAGMA synchronous", "PRAGMA synchronous = OFF", "PRAGMA synchronous = 0",
                "PRAGMA main.synchronous = NORMAL",
            }
            ctx.sqlite.with_open(path, function(db)
                local function check(handle)
                    for _, sql in refused do
                        for _, method in {"execute", "query"} do
                            local ok, err = pcall(function() handle[method](handle, sql) end)
                            assert(not ok and string.find(tostring(err), "not authorized", 1, true), `{method} {sql}: {err}`)
                        end
                    end
                    local ok, err = pcall(function() handle:query("SELECT * FROM pragma_synchronous") end)
                    assert(not ok and string.find(tostring(err), "not authorized", 1, true), tostring(err))
                end
                check(db)
                db:transaction(check)
                assert(level(db) == 2, level(db))
            end)
        "#,
            &root.path().join("refused.sqlite3"),
        )?;
        Ok(())
    }

    #[test]
    fn host_deadline_takes_priority_when_the_backup_is_also_stalled() {
        let mut progress = BackupProgress {
            furthest: 8,
            advanced: Instant::now(),
        };
        let deadline = Instant::now() + Duration::from_millis(30);
        let result = InterruptHandle::default().run_until(deadline, || {
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            progress.observe(8, progress.advanced + Duration::from_secs(5))
        });
        assert!(
            result
                .unwrap_err()
                .downcast_ref::<crate::DeadlineExceeded>()
                .is_some()
        );
    }

    #[test]
    fn repeated_backup_prefixes_expire_while_forward_progress_extends_the_budget()
    -> Result<(), Box<dyn std::error::Error>> {
        use rusqlite::backup::{Backup, StepResult};
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("source.db");
        let writer = Connection::open(&file)?;
        writer.execute_batch(
            "CREATE TABLE data(payload); INSERT INTO data VALUES(zeroblob(1048576))",
        )?;
        let source = Connection::open(file)?;
        let mut target = Connection::open_in_memory()?;
        let backup = Backup::new(&source, &mut target)?;
        let start = Instant::now();
        let mut progress = BackupProgress {
            furthest: 0,
            advanced: start,
        };
        for second in 0..=5 {
            // A commit between each native step makes SQLite recopy the first eight pages.
            writer.execute("UPDATE data SET rowid=rowid+1", [])?;
            assert_eq!(backup.step(8)?, StepResult::More);
            let step = backup.progress();
            let result = progress.observe(
                step.pagecount - step.remaining,
                start + Duration::from_secs(second),
            );
            assert_eq!(result.is_err(), second == 5);
        }
        let mut second = 5;
        while backup.step(8)? == StepResult::More {
            second += 4;
            let step = backup.progress();
            progress.observe(
                step.pagecount - step.remaining,
                start + Duration::from_secs(second),
            )?;
        }
        assert!(second > 10);
        Ok(())
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Stop {
        Deadline,
        Interrupt,
    }

    /// Runs `db:transaction` until its lock wait is stopped, and returns the
    /// error. Fino's own busy handler does the waiting. A wrapper around it
    /// records the calls SQLite makes and requests the interrupt from inside
    /// the first one, so no timing decides where the interrupt lands.
    ///
    /// The callback marks its first and last step. A handler call before the
    /// first comes from BEGIN, and one after the last comes from COMMIT.
    fn stop_a_lock_wait(
        database: &mut Database,
        waits_in_commit: bool,
        stop: Stop,
    ) -> mlua::Result<Error> {
        // Without the deadline or the interrupt, the wait would last this long.
        let budget = Duration::from_secs(60);
        let mut wait = bounded_busy_handler(budget);
        let steps = Arc::new(AtomicUsize::new(0));
        let waits = Arc::new(AtomicUsize::new(0));
        let misplaced = Arc::new(AtomicUsize::new(0));
        let expected_steps = if waits_in_commit { 2 } else { 0 };
        let interrupt = InterruptHandle::default();
        {
            let (steps, waits, misplaced) = (steps.clone(), waits.clone(), misplaced.clone());
            let interrupt = interrupt.clone();
            database
                .connection
                .busy_handler(Some(move |count| {
                    waits.fetch_add(1, Ordering::Relaxed);
                    if steps.load(Ordering::Relaxed) != expected_steps {
                        misplaced.fetch_add(1, Ordering::Relaxed);
                    }
                    if stop == Stop::Interrupt {
                        assert!(interrupt.request());
                    }
                    wait(count)
                }))
                .map_err(Error::external)?;
        }

        let lua = Lua::new();
        let mark = {
            let steps = steps.clone();
            lua.create_function(move |_, ()| {
                steps.fetch_add(1, Ordering::Relaxed);
                Ok(())
            })?
        };
        let work = lua
            .load(
                r#"
                local db, mark = ...
                db:transaction(function(tx)
                    mark()
                    tx:execute("INSERT INTO visits VALUES ('script')")
                    mark()
                end, {mode = "immediate"})
            "#,
            )
            .into_function()?;
        let started = Instant::now();
        let result = lua.scope(|scope| {
            let db = scope.create_userdata_ref_mut(database)?;
            let run = || work.call::<()>((db, mark));
            match stop {
                Stop::Deadline => interrupt.run_until(Instant::now() + Duration::from_secs(1), run),
                Stop::Interrupt => interrupt.run(run),
            }
        });

        let waits = waits.load(Ordering::Relaxed);
        assert!(started.elapsed() < budget / 2, "the wait was not cut short");
        assert!(waits > 0, "SQLite never waited for the lock");
        assert_eq!(misplaced.load(Ordering::Relaxed), 0, "waited elsewhere");
        assert_eq!(steps.load(Ordering::Relaxed), expected_steps);
        if stop == Stop::Interrupt {
            assert_eq!(waits, 1, "the wait went on after the interrupt");
        }
        Ok(result.unwrap_err())
    }

    fn assert_stopped_by(error: &Error, stop: Stop) {
        let expected = match stop {
            Stop::Deadline => error.downcast_ref::<crate::DeadlineExceeded>().is_some(),
            Stop::Interrupt => error.downcast_ref::<crate::Interrupted>().is_some(),
        };
        assert!(expected, "{stop:?}: {error}");
    }

    /// The stopped connection is still open, and holds no transaction or lock.
    fn assert_rolled_back(database: &Database, other: &Connection) -> rusqlite::Result<()> {
        assert!(database.connection.is_autocommit());
        other.busy_timeout(Duration::ZERO)?;
        other.execute_batch("BEGIN EXCLUSIVE")?;
        let rows: i64 = other.query_row(
            "SELECT count(*) FROM visits WHERE name = 'script'",
            [],
            |row| row.get(0),
        )?;
        other.execute_batch("ROLLBACK")?;
        assert_eq!(rows, 0);
        // The connection works again once the lock is free.
        database
            .connection
            .execute("INSERT INTO visits VALUES ('after')", [])?;
        Ok(())
    }

    fn visits(journal: &str) -> Result<(tempfile::TempDir, Database, Connection), Error> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("visits.sqlite3");
        let other = Connection::open(&path).map_err(Error::external)?;
        other
            .pragma_update(None, "journal_mode", journal)
            .and_then(|()| other.execute_batch("CREATE TABLE visits (name TEXT NOT NULL)"))
            .map_err(Error::external)?;
        let database = Database::new(Connection::open(&path).map_err(Error::external)?)?;
        Ok((root, database, other))
    }

    #[test]
    fn a_deadline_or_interrupt_ends_a_lock_wait_inside_begin_immediate()
    -> Result<(), Box<dyn std::error::Error>> {
        for journal in ["DELETE", "WAL"] {
            for stop in [Stop::Deadline, Stop::Interrupt] {
                let (_root, mut database, other) = visits(journal)?;
                other.execute_batch("BEGIN IMMEDIATE")?;
                let error = stop_a_lock_wait(&mut database, false, stop)?;
                assert_stopped_by(&error, stop);
                other.execute_batch("ROLLBACK")?;
                assert_rolled_back(&database, &other)?;
            }
        }
        Ok(())
    }

    #[test]
    fn a_write_with_returning_that_cannot_commit_is_undone()
    -> Result<(), Box<dyn std::error::Error>> {
        // In rollback-journal mode an open reader lets a writer write, and
        // blocks its commit. The rows are read by then.
        let (_root, mut database, other) = visits("DELETE")?;
        other.execute_batch("BEGIN; SELECT count(*) FROM visits")?;
        let lua = Lua::new();
        let work = lua
            .load(
                "local db = ... db:query(\"INSERT INTO visits VALUES ('script') RETURNING name\")",
            )
            .into_function()?;
        let error = lua
            .scope(|scope| work.call::<()>(scope.create_userdata_ref_mut(&mut database)?))
            .unwrap_err();
        assert!(failure(&lua, Value::Error(Box::new(error)))?.is_some());
        other.execute_batch("ROLLBACK")?;
        assert_rolled_back(&database, &other)?;
        Ok(())
    }

    #[test]
    fn a_deadline_or_interrupt_ends_a_lock_wait_inside_commit_and_rolls_back()
    -> Result<(), Box<dyn std::error::Error>> {
        for stop in [Stop::Deadline, Stop::Interrupt] {
            // In rollback-journal mode an open reader lets a writer begin and
            // write, and blocks its commit.
            let (_root, mut database, other) = visits("DELETE")?;
            other.execute_batch("BEGIN; SELECT count(*) FROM visits")?;
            let error = stop_a_lock_wait(&mut database, true, stop)?;
            assert_stopped_by(&error, stop);
            // The reader still holds its lock, so the rollback did not wait for it.
            assert!(database.connection.is_autocommit());
            other.execute_batch("ROLLBACK")?;
            assert_rolled_back(&database, &other)?;
        }
        Ok(())
    }
}
