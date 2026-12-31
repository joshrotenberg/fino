//! Subprocess capture, inherited output, and scope-owned live pipes.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use mlua::{AnyUserData, Lua, MultiValue, Table, Value};

use crate::{InterruptHandle, ScriptExit, seconds};

const DEFAULT_OUTPUT: usize = 1024 * 1024;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_GRACE: Duration = Duration::from_secs(3600);

#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Run,
    Spawn,
    Pipeline,
    Pty,
    Exit,
    #[cfg(not(unix))]
    ParentId,
    Alive,
}

impl Operation {
    fn name(self) -> &'static str {
        match self {
            Self::Run => "ctx.process.run",
            Self::Spawn => "ctx.process.spawn",
            Self::Pipeline => "ctx.process.pipeline",
            Self::Pty => "ctx.process.spawn_pty",
            Self::Exit => "ctx.process.exit",
            #[cfg(not(unix))]
            Self::ParentId => "ctx.process.parent_id",
            Self::Alive => "ctx.process.alive",
        }
    }

    fn invalid(self, message: impl std::fmt::Display) -> mlua::Error {
        mlua::Error::runtime(format!("{}: {message}", self.name()))
    }

    fn text(self, value: Value, label: &str) -> mlua::Result<String> {
        let Value::String(value) = value else {
            return Err(self.invalid(format!("{label} must be a string")));
        };
        let value = value
            .to_str()
            .map_err(|_| self.invalid(format!("{label} must be UTF-8")))?
            .to_owned();
        if value.contains('\0') {
            return Err(self.invalid(format!("{label} contains NUL")));
        }
        Ok(value)
    }

    fn dimension(self, value: Value, label: &str) -> mlua::Result<u16> {
        match value {
            Value::Integer(size) if (1..=i64::from(u16::MAX)).contains(&size) => Ok(size as u16),
            _ => Err(self.invalid(format!("{label} must be an integer between 1 and 65535"))),
        }
    }
}

#[derive(Clone, Copy, Default)]
enum OutputMode {
    #[default]
    Capture,
    Inherit,
}

impl OutputMode {
    fn parse(value: Value, label: &str) -> mlua::Result<Self> {
        match Operation::Run.text(value, label)?.as_str() {
            "capture" => Ok(Self::Capture),
            "inherit" => Ok(Self::Inherit),
            _ => Err(Operation::Run.invalid(format!("{label} must be capture or inherit"))),
        }
    }
}

#[cfg_attr(not(unix), allow(dead_code))]
struct Request {
    argv: Vec<String>,
    cwd: Option<PathBuf>,
    env: Vec<(String, Option<String>)>,
    input: Vec<u8>,
    limit: usize,
    timeout: Option<Duration>,
    grace: Duration,
    stdout: OutputMode,
    stderr: OutputMode,
    rows: u16,
    columns: u16,
}

impl Request {
    fn parse(args: MultiValue, op: Operation) -> mlua::Result<Self> {
        if args.is_empty() || args.len() > 2 {
            return Err(op.invalid("expected argv and optional options table"));
        }
        let Value::Table(argv) = &args[0] else {
            return Err(op.invalid("argv must be a dense string sequence"));
        };
        // Table::pairs uses raw lua_next, not __pairs/__index/__len.
        let mut entries = BTreeMap::new();
        for pair in argv.pairs::<Value, Value>() {
            let (key, value) = pair?;
            let Value::Integer(index) = key else {
                return Err(op.invalid("argv keys must be positive integers"));
            };
            if index < 1 {
                return Err(op.invalid("argv keys must be positive integers"));
            }
            entries.insert(index, op.text(value, "argv entry")?);
        }
        if entries.is_empty()
            || entries.keys().copied().ne(1..=entries.len() as i64)
            || entries[&1].is_empty()
        {
            return Err(op.invalid("argv must be dense with a nonempty executable"));
        }
        let mut request = Self {
            argv: entries.into_values().collect(),
            cwd: None,
            env: Vec::new(),
            input: Vec::new(),
            limit: DEFAULT_OUTPUT,
            timeout: None,
            grace: Duration::ZERO,
            stdout: OutputMode::Capture,
            stderr: OutputMode::Capture,
            rows: 24,
            columns: 80,
        };
        let options = match args.get(1) {
            None | Some(Value::Nil) => return Ok(request),
            Some(Value::Table(table)) => table,
            _ => return Err(op.invalid("options must be a table")),
        };
        for pair in options.pairs::<Value, Value>() {
            let (key, value) = pair?;
            match op.text(key, "option key")?.as_str() {
                "cwd" => {
                    let cwd = op.text(value, "cwd")?;
                    if cwd.is_empty() {
                        return Err(op.invalid("cwd must be nonempty"));
                    }
                    request.cwd = Some(cwd.into());
                }
                "env" => {
                    let Value::Table(env) = value else {
                        return Err(op.invalid("env must be a table"));
                    };
                    for pair in env.pairs::<Value, Value>() {
                        let (key, value) = pair?;
                        let key = op.text(key, "environment key")?;
                        if key.is_empty() || key.contains('=') {
                            return Err(op.invalid("invalid environment key"));
                        }
                        let value = match value {
                            Value::Boolean(false) => None,
                            value => Some(op.text(value, "environment value")?),
                        };
                        request.env.push((key, value));
                    }
                }
                "input" if op == Operation::Run => {
                    let Value::String(input) = value else {
                        return Err(op.invalid("input must be a byte string"));
                    };
                    if input.as_bytes().len() > MAX_BYTES {
                        return Err(op.invalid("input exceeds 16 MiB"));
                    }
                    request.input = input.as_bytes().to_vec();
                }
                "max_output" if op == Operation::Run => {
                    let Value::Integer(limit) = value else {
                        return Err(op.invalid("max_output must be an integer"));
                    };
                    if !(1..=MAX_BYTES as i64).contains(&limit) {
                        return Err(op.invalid("max_output must be between 1 byte and 16 MiB"));
                    }
                    request.limit = limit as usize;
                }
                "timeout" if op == Operation::Run => {
                    let timeout = seconds::positive(&value).ok_or_else(|| {
                        op.invalid("timeout must be a finite number of seconds greater than 0")
                    })?;
                    request.timeout = Some(timeout);
                }
                "timeout_ms" if op == Operation::Run => {
                    return Err(op.invalid(seconds::REPLACED));
                }
                "grace" => {
                    request.grace = seconds::positive(&value)
                        .filter(|grace| *grace <= MAX_GRACE)
                        .ok_or_else(|| {
                            op.invalid(
                                "grace must be a number of seconds greater than 0 and at most 3600",
                            )
                        })?;
                }
                "stdout" if op == Operation::Run => {
                    request.stdout = OutputMode::parse(value, "stdout")?
                }
                "stderr" if op == Operation::Run => {
                    request.stderr = OutputMode::parse(value, "stderr")?
                }
                "rows" if op == Operation::Pty => request.rows = op.dimension(value, "rows")?,
                "columns" if op == Operation::Pty => {
                    request.columns = op.dimension(value, "columns")?
                }
                key => return Err(op.invalid(format!("unknown option {key}"))),
            }
        }
        Ok(request)
    }
}

#[derive(Default)]
struct Capture {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    code: Option<i32>,
    signal: Option<i32>,
    written: usize,
    input_len: usize,
    stdout_mode: OutputMode,
    stderr_mode: OutputMode,
}

impl Capture {
    fn table(self, lua: &Lua) -> mlua::Result<Table> {
        let table = exit_table(lua, self.code, self.signal)?;
        if matches!(self.stdout_mode, OutputMode::Capture) {
            table.raw_set("stdout", lua.create_string(self.stdout)?)?;
        }
        if matches!(self.stderr_mode, OutputMode::Capture) {
            table.raw_set("stderr", lua.create_string(self.stderr)?)?;
        }
        table.raw_set("stdin_bytes", self.written)?;
        table.raw_set("stdin_complete", self.written == self.input_len)?;
        Ok(table)
    }
}

fn exit_table(lua: &Lua, code: Option<i32>, signal: Option<i32>) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.raw_set("success", code == Some(0))?;
    table.raw_set("status", code.or_else(|| signal.map(|sig| 128 + sig)))?;
    table.raw_set("signal", signal)?;
    Ok(table)
}

/// Failure to start or complete a process call, including an expired deadline.
/// A normal nonzero exit is a process result.
pub struct ProcessError {
    pub kind: &'static str,
    message: String,
    pub os_code: Option<i32>,
    partial: Option<Box<Capture>>,
    operation: Operation,
}

impl ProcessError {
    /// Bytes captured before a running child failed. A spawn failure has no output.
    pub fn partial_output(&self) -> Option<(&[u8], &[u8])> {
        self.partial
            .as_ref()
            .map(|c| (c.stdout.as_slice(), c.stderr.as_slice()))
    }

    fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            os_code: None,
            partial: None,
            operation: Operation::Run,
        }
    }

    #[cfg(unix)]
    fn io(kind: &'static str, error: std::io::Error) -> Self {
        Self {
            os_code: error.raw_os_error(),
            ..Self::new(kind, error.to_string())
        }
    }

    #[cfg(unix)]
    fn spawn(program: &str, error: std::io::Error) -> Self {
        let name = std::path::Path::new(program)
            .components()
            .next_back()
            .expect("validated nonempty executable")
            .as_os_str();
        Self {
            os_code: error.raw_os_error(),
            ..Self::new("spawn", format!("{name:?}: {error}"))
        }
    }

    /// Describe a failed launch. The child reports a failed chdir with the
    /// same OS error as a missing executable, so name the working directory
    /// when it is the part that cannot be entered.
    #[cfg(unix)]
    fn launch(command: &std::process::Command, program: &str, error: std::io::Error) -> Self {
        let Some(cwd) = command.get_current_dir().filter(|cwd| !cwd.is_dir()) else {
            return Self::spawn(program, error);
        };
        // Like the executable, report only the final component.
        let name = cwd
            .components()
            .next_back()
            .map_or(cwd.as_os_str(), |component| component.as_os_str());
        Self {
            os_code: error.raw_os_error(),
            ..Self::new("spawn", format!("cwd {name:?}: {error}"))
        }
    }

    fn for_operation(mut self, operation: Operation) -> Self {
        self.operation = operation;
        self
    }
}

impl std::fmt::Display for ProcessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: {}: {}",
            self.operation.name(),
            self.kind,
            self.message
        )
    }
}

impl std::fmt::Debug for ProcessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for ProcessError {}

pub(crate) fn module(lua: &Lua, interrupt: InterruptHandle) -> mlua::Result<Table> {
    let module = lua.create_table()?;
    let run_interrupt = interrupt.clone();
    let spawn_interrupt = interrupt.clone();
    let pipeline_interrupt = interrupt.clone();
    let exit_interrupt = interrupt.clone();
    module.raw_set(
        "run",
        lua.create_function(move |lua, args: MultiValue| {
            let request = Request::parse(args, Operation::Run)?;
            run_interrupt.run(|| {
                execute(request, &run_interrupt)?
                    .map_err(mlua::Error::external)?
                    .table(lua)
            })
        })?,
    )?;
    module.raw_set(
        "spawn",
        lua.create_function(
            move |lua, (owner, argv, opts): (AnyUserData, Value, Value)| {
                let request =
                    Request::parse(MultiValue::from_vec(vec![argv, opts]), Operation::Spawn)?;
                spawn(lua, owner, request, &spawn_interrupt)
            },
        )?,
    )?;
    module.raw_set(
        "pipeline",
        lua.create_function(
            move |lua, (owner, stages, opts): (AnyUserData, Value, Value)| {
                let requests = pipeline_requests(stages, opts)?;
                spawn_pipeline(lua, owner, requests, &pipeline_interrupt)
            },
        )?,
    )?;
    module.raw_set(
        "spawn_pty",
        lua.create_function(
            move |lua, (owner, argv, opts): (AnyUserData, Value, Value)| {
                let request =
                    Request::parse(MultiValue::from_vec(vec![argv, opts]), Operation::Pty)?;
                spawn_pty(lua, owner, request, &interrupt)
            },
        )?,
    )?;
    module.raw_set(
        "exit",
        lua.create_function(move |_, (status, message): (Value, Value)| {
            Err::<(), _>(exit_interrupt.exit(script_exit(status, message)?))
        })?,
    )?;
    module.raw_set("id", lua.create_function(|_, ()| Ok(std::process::id()))?)?;
    module.raw_set("parent_id", lua.create_function(|_, ()| parent_id())?)?;
    module.raw_set(
        "alive",
        lua.create_function(|_, pid: Value| process_alive(process_id(&pid)?))?,
    )?;
    Ok(module)
}

fn script_exit(status: Value, message: Value) -> mlua::Result<ScriptExit> {
    let op = Operation::Exit;
    let status = match status {
        Value::Integer(status) => u8::try_from(status).ok(),
        // Negative zero arrives as a float.
        Value::Number(0.0) => Some(0),
        _ => None,
    }
    .ok_or_else(|| op.invalid("status must be an integer between 0 and 255"))?;
    let message = match message {
        Value::Nil => None,
        Value::String(message) => Some(message.as_bytes().to_vec()),
        _ => return Err(op.invalid("message must be a string")),
    };
    Ok(ScriptExit::new(status, message))
}

/// The upper bound is a POSIX `pid_t` and a Windows process id respectively.
#[cfg(not(windows))]
const MAX_PROCESS_ID: i64 = i32::MAX as i64;
#[cfg(windows)]
const MAX_PROCESS_ID: i64 = u32::MAX as i64;

/// Reject zero and negative values, which address process groups in `kill(2)`.
fn process_id(value: &Value) -> mlua::Result<i64> {
    match *value {
        Value::Integer(pid) if (1..=MAX_PROCESS_ID).contains(&pid) => Ok(pid),
        _ => Err(Operation::Alive.invalid(format!(
            "pid must be a whole number between 1 and {MAX_PROCESS_ID}"
        ))),
    }
}

/// `None` when the parent is outside the caller's PID namespace.
#[cfg(unix)]
fn parent_id() -> mlua::Result<Option<i32>> {
    Ok(rustix::process::getppid().map(|pid| pid.as_raw_nonzero().get()))
}

#[cfg(unix)]
fn process_alive(pid: i64) -> mlua::Result<bool> {
    use rustix::{io::Errno, process::Pid};
    let pid = i32::try_from(pid)
        .ok()
        .and_then(Pid::from_raw)
        .expect("validated process id");
    match rustix::process::test_kill_process(pid) {
        // The process exists, but the caller may not signal it.
        Ok(()) | Err(Errno::PERM) => Ok(true),
        Err(Errno::SRCH) => Ok(false),
        Err(error) => Err(mlua::Error::external(
            ProcessError::io("io", error.into()).for_operation(Operation::Alive),
        )),
    }
}

#[cfg(not(unix))]
fn parent_id() -> mlua::Result<Option<i32>> {
    Err(mlua::Error::external(
        ProcessError::new("unsupported", "parent process lookup requires Unix")
            .for_operation(Operation::ParentId),
    ))
}

#[cfg(not(unix))]
fn process_alive(_: i64) -> mlua::Result<bool> {
    Err(mlua::Error::external(
        ProcessError::new("unsupported", "process liveness lookup requires Unix")
            .for_operation(Operation::Alive),
    ))
}

fn pipeline_requests(stages: Value, options: Value) -> mlua::Result<Vec<Request>> {
    let op = Operation::Pipeline;
    let invalid = || op.invalid("stages must be a nonempty dense sequence of argv arrays");
    let Value::Table(stages) = stages else {
        return Err(invalid());
    };
    let length = stages.raw_len();
    let mut count = 0;
    for pair in stages.pairs::<Value, Value>() {
        let (key, _) = pair?;
        if !matches!(key, Value::Integer(index) if (1..=length as i64).contains(&index)) {
            return Err(invalid());
        }
        count += 1;
    }
    if length == 0 || count != length {
        return Err(invalid());
    }
    (1..=length)
        .map(|index| {
            Request::parse(
                MultiValue::from_vec(vec![stages.raw_get(index)?, options.clone()]),
                op,
            )
        })
        .collect()
}

#[cfg(not(unix))]
fn spawn(_: &Lua, _: AnyUserData, _: Request, _: &InterruptHandle) -> mlua::Result<Table> {
    Err(mlua::Error::external(
        ProcessError::new("unsupported", "live child handles currently require Unix")
            .for_operation(Operation::Spawn),
    ))
}

#[cfg(not(unix))]
fn spawn_pipeline(
    _: &Lua,
    _: AnyUserData,
    _: Vec<Request>,
    _: &InterruptHandle,
) -> mlua::Result<Table> {
    Err(mlua::Error::external(
        ProcessError::new("unsupported", "live pipelines currently require Unix")
            .for_operation(Operation::Pipeline),
    ))
}

#[cfg(not(unix))]
fn execute(_: Request, _: &InterruptHandle) -> mlua::Result<Result<Capture, ProcessError>> {
    Ok(Err(ProcessError::new(
        "unsupported",
        "process execution currently requires Unix",
    )))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn spawn_pty(_: &Lua, _: AnyUserData, _: Request, _: &InterruptHandle) -> mlua::Result<Table> {
    Err(mlua::Error::external(
        ProcessError::new(
            "unsupported",
            "pseudoterminals currently require macOS or Linux",
        )
        .for_operation(Operation::Pty),
    ))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
use unix::pty::spawn_pty;

#[cfg(unix)]
use unix::{
    execute,
    live::{spawn, spawn_pipeline},
};

/// What the `fino` program does for the process that stops its children when it
/// is killed. A Rust host needs none of this.
#[cfg(unix)]
#[doc(hidden)]
pub mod child_guard {
    pub use super::unix::guard::{enter, finish};
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::io::{self, Read, Write};
    use std::os::fd::AsFd;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, ExitStatus};
    use std::time::Instant;

    use mlua::ErrorContext;
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    use rustix::process::{Pid, Signal, kill_process, kill_process_group};

    use launch::{Child, Group, Stdio};

    pub(super) mod guard;
    mod launch;
    pub(super) mod live;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(super) mod pty;

    const PIPE_CHUNK: usize = 8192;
    const DRAIN: Duration = Duration::from_millis(250);
    const TICK: Duration = Duration::from_millis(10);
    const DRAIN_CHUNKS: usize = 64;
    const GRACE_TICK: Duration = Duration::from_millis(5);
    const GROUP_TICK: Duration = Duration::from_millis(20);
    const KILL_PAUSE: Duration = Duration::from_millis(1);
    const KILL_ROUNDS: u32 = 250;

    fn poll_interval(
        complete: bool,
        timeout: Option<Duration>,
        elapsed: Duration,
    ) -> Result<Option<Duration>, ProcessError> {
        // A child can finish during a poll without waking it. Honor observed
        // completion before deciding whether to keep waiting.
        if complete {
            return Ok(None);
        }
        let Some(timeout) = timeout else {
            return Ok(Some(TICK));
        };
        let remaining = timeout.saturating_sub(elapsed);
        if remaining.is_zero() {
            return Err(ProcessError::new(
                "timeout",
                format!("exceeded {} s deadline", seconds_text(timeout)),
            ));
        }
        Ok(Some(TICK.min(remaining)))
    }

    /// Print the digits that the script wrote. `as_secs_f64` turns 1.118 into
    /// 1.1179999999999999.
    fn seconds_text(duration: Duration) -> String {
        format!("{}.{:09}", duration.as_secs(), duration.subsec_nanos())
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }

    /// What to do with a child's terminal, so that unread output there does
    /// not keep the child from ending.
    #[derive(Clone, Copy)]
    enum Relief {
        /// Keep what a running program wrote, up to a limit.
        Keep,
        /// Keep what is left of a program that is ending.
        KeepRest,
        /// Throw away what is there. Nobody will read it.
        Discard,
        /// Close it. Its processes get a hangup and unread output is lost.
        HangUp,
    }

    struct OwnedChild {
        child: Child,
        reaped: bool,
        grace: Duration,
        /// When the grace period began.
        asked: Option<Instant>,
        /// Why an earlier stop could not kill the group, for the next one.
        refused: Option<io::Error>,
        terminal: Option<Box<dyn Fn(Relief)>>,
    }

    impl OwnedChild {
        fn new(child: Child, grace: Duration) -> Self {
            Self {
                child,
                reaped: false,
                grace,
                asked: None,
                refused: None,
                terminal: None,
            }
        }

        /// Let the child end although nobody reads its terminal. Only macOS
        /// makes it wait for that.
        fn keep_output(&self) {
            if let Some(relieve) = &self.terminal
                && cfg!(target_os = "macos")
            {
                relieve(if self.child.is_exiting() {
                    Relief::KeepRest
                } else {
                    Relief::Keep
                });
            }
        }

        fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            let status = self.child.try_wait()?;
            if status.is_some() {
                self.reaped = true;
                self.child.stdin.take();
            } else {
                self.keep_output();
            }
            Ok(status)
        }

        /// Whether the direct child has ended, without reaping it.
        fn has_exited(&self) -> io::Result<bool> {
            self.child.has_exited()
        }

        fn signal_group(&mut self, signal: Signal) -> rustix::io::Result<bool> {
            if self.reaped {
                return Ok(false);
            }
            match kill_process_group(self.child.process(), signal) {
                Ok(()) => Ok(true),
                Err(rustix::io::Errno::SRCH) => Ok(false),
                // macOS rejects a group signal when nobody in the group can
                // take it. That is normal once the child has ended or is on
                // its way out and left nobody behind.
                Err(rustix::io::Errno::PERM) if self.child.is_exiting() => Ok(false),
                Err(error) => Err(error),
            }
        }

        /// Begin the grace period, if there is one: ask the group to end.
        fn ask(&mut self) {
            if self.grace.is_zero() || self.asked.is_some() {
                return;
            }
            // Some programs end only when their input does.
            self.child.stdin.take();
            if matches!(self.signal_group(Signal::TERM), Ok(true)) {
                self.asked = Some(Instant::now());
                self.child.asked(self.grace);
                // A stopped process handles SIGTERM once it goes on.
                let _ = self.signal_group(Signal::CONT);
            }
        }

        /// How long to pause before the next look at a group that has time
        /// left to end, or `None` when it is time to kill it. This keeps the
        /// child's output moving, so that a full pipe does not hold it up.
        fn ending(&mut self) -> Option<Duration> {
            drain(&mut self.child.stdout, &mut Vec::new(), 0, 0);
            drain(&mut self.child.stderr, &mut Vec::new(), 0, 0);
            if let Some(relieve) = &self.terminal {
                relieve(Relief::Discard);
            }
            let asked = self.asked?;
            let left = self.grace.saturating_sub(asked.elapsed());
            let exited = !matches!(self.has_exited(), Ok(false));
            // A shell ends at once, while its program cleans up.
            if left.is_zero() || exited && !group_is_running(self.child.process()) {
                // Other stages of a pipeline can take longer. Do not look at
                // this one again.
                self.asked = None;
                self.grace = Duration::ZERO;
                return None;
            }
            self.child.asked(left);
            Some(left.min(if exited { GROUP_TICK } else { GRACE_TICK }))
        }

        /// Stop the whole group. With a grace period, SIGTERM comes first and
        /// the group has that long to end. `drain` empties pipes that the
        /// caller has taken from the child.
        fn stop(&mut self, mut drain: impl FnMut()) -> io::Result<()> {
            if let Some(error) = self.refused.take() {
                return Err(error);
            }
            self.ask();
            while let Some(pause) = self.ending() {
                drain();
                std::thread::sleep(pause);
            }
            let killed = self.kill();
            // Not before, or a program could take its input as complete. One
            // that could not be killed, as one of another user, must not wait
            // for input or for a reader.
            self.child.stdin.take();
            self.child.stdout.take();
            self.child.stderr.take();
            killed
        }

        /// Kill the whole group. Call this before the direct child is reaped,
        /// also when it has already ended and only background processes remain.
        fn kill(&mut self) -> io::Result<()> {
            match self.signal_group(Signal::KILL) {
                Ok(mut remain) => {
                    // On macOS a process that is being forked can miss a signal
                    // sent to its group, so repeat it until only zombies are
                    // left. Linux restarts such a fork after the signal.
                    for _ in 0..KILL_ROUNDS {
                        if cfg!(target_os = "linux") || !remain {
                            break;
                        }
                        std::thread::sleep(KILL_PAUSE);
                        remain = self.signal_group(Signal::KILL).unwrap_or(false);
                    }
                    Ok(())
                }
                Err(error) => {
                    // Preserve the group error even if direct-child fallback succeeds.
                    let fallback = kill_process(self.child.process(), Signal::KILL);
                    Err(io::Error::other(format!(
                        "group kill: {error}; direct-child fallback: {fallback:?}"
                    )))
                }
            }
        }

        fn wait(&mut self) -> io::Result<ExitStatus> {
            if let Some(relieve) = self.terminal.take() {
                relieve(Relief::HangUp);
            }
            let status = self.child.wait()?;
            self.reaped = true;
            Ok(status)
        }
    }

    impl Drop for OwnedChild {
        fn drop(&mut self) {
            if !self.reaped {
                let _ = self.stop(|| ());
                let _ = self.wait();
            }
        }
    }

    fn nonblocking(fd: &impl AsFd) -> io::Result<()> {
        fcntl_setfl(fd, fcntl_getfl(fd)? | OFlags::NONBLOCK)?;
        Ok(())
    }

    fn status(capture: &mut Capture, status: ExitStatus) {
        capture.code = status.code();
        capture.signal = status.signal();
    }

    fn stdio(mode: OutputMode) -> Stdio {
        match mode {
            OutputMode::Capture => Stdio::Piped,
            OutputMode::Inherit => Stdio::Inherit,
        }
    }

    // One bounded read per stream per turn prevents a noisy child starving input
    // or cancellation. Read one byte beyond the budget to distinguish exact fit.
    fn read<R: Read>(
        pipe: &mut Option<R>,
        bytes: &mut Vec<u8>,
        remaining: usize,
    ) -> Result<(), ProcessError> {
        let Some(reader) = pipe.as_mut() else {
            return Ok(());
        };
        let mut buffer = [0; PIPE_CHUNK];
        let size = buffer.len().min(remaining.saturating_add(1));
        match reader.read(&mut buffer[..size]) {
            Ok(0) => {
                *pipe = None;
            }
            Ok(n) => {
                bytes.extend_from_slice(&buffer[..n.min(remaining)]);
                if n > remaining {
                    return Err(ProcessError::new(
                        "output-limit",
                        "combined output exceeded max_output",
                    ));
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(ProcessError::io("io", error)),
        }
        Ok(())
    }

    /// Whether a member of the group can still run, once its leader has ended
    /// and waits to be reaped. Zombies cannot run.
    #[cfg(target_os = "linux")]
    fn group_is_running(group: Pid) -> bool {
        let group_id = group.as_raw_nonzero().get();
        // Whether a member has ended, and `None` for any other process.
        let ended = |process: &std::path::Path| {
            let stat = std::fs::read(process.join("stat")).ok()?;
            let stat = String::from_utf8_lossy(&stat);
            // The name before the last parenthesis can hold any character.
            let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
            let (state, _parent, member) = (fields.next()?, fields.next()?, fields.next()?);
            // Other threads can go on when the main thread has ended.
            let threads = fields.nth(14)?;
            (member.parse() == Ok(group_id))
                .then(|| state == "X" || state == "Z" && matches!(threads, "0" | "1"))
        };
        // Without the leader's entry, `/proc` is missing or shows the processes
        // of another namespace. A group with a zombie accepts signals, so this
        // can only tell that nobody is left at all.
        if ended(format!("/proc/{group_id}").as_ref()) != Some(true) {
            let test = rustix::process::test_kill_process_group(group);
            return test != Err(rustix::io::Errno::SRCH);
        }
        let found = || {
            std::fs::read_dir("/proc").is_ok_and(|entries| {
                entries.flatten().any(|entry| {
                    entry.file_name().as_encoded_bytes()[0].is_ascii_digit()
                        && ended(&entry.path()) == Some(false)
                })
            })
        };
        // One pass can miss a process that is forked meanwhile by a member
        // that then ends.
        found() || found()
    }

    /// macOS rejects a signal to a group that only has zombies left.
    #[cfg(not(target_os = "linux"))]
    fn group_is_running(group: Pid) -> bool {
        rustix::process::test_kill_process_group(group).is_ok()
    }

    /// Read what is available. Keep what fits beside the `other` stream's bytes
    /// and drop the rest.
    fn drain<R: Read>(pipe: &mut Option<R>, bytes: &mut Vec<u8>, other: usize, limit: usize) {
        let mut buffer = [0; PIPE_CHUNK];
        // A child that never stops writing must not hold up the caller.
        for _ in 0..DRAIN_CHUNKS {
            let Some(Ok(count)) = pipe.as_mut().map(|reader| reader.read(&mut buffer)) else {
                return;
            };
            if count == 0 {
                *pipe = None;
            }
            let room = limit.saturating_sub(bytes.len() + other);
            bytes.extend_from_slice(&buffer[..count.min(room)]);
        }
    }

    fn command(request: &Request) -> Result<Command, ProcessError> {
        let executable = std::path::Path::new(&request.argv[0]);
        let mut command = if request.argv[0].contains('/') && !executable.is_absolute() {
            let cwd = if let Some(cwd) = request.cwd.as_ref().filter(|cwd| cwd.is_absolute()) {
                cwd.clone()
            } else {
                std::env::current_dir()
                    .map_err(|error| ProcessError::spawn(&request.argv[0], error))?
                    .join(
                        request
                            .cwd
                            .as_deref()
                            .unwrap_or_else(|| std::path::Path::new(".")),
                    )
            };
            Command::new(cwd.join(executable))
        } else {
            Command::new(executable)
        };
        if let Some(cwd) = &request.cwd {
            command.current_dir(cwd);
        }
        command.args(&request.argv[1..]);
        for (key, value) in &request.env {
            match value {
                Some(value) => {
                    command.env(key, value);
                }
                None => {
                    command.env_remove(key);
                }
            }
        }
        Ok(command)
    }

    pub(super) fn execute(
        request: Request,
        interrupt: &InterruptHandle,
    ) -> mlua::Result<Result<Capture, ProcessError>> {
        let command = match command(&request) {
            Ok(command) => command,
            Err(error) => return Ok(Err(error)),
        };
        let stdin = if request.input.is_empty() {
            Stdio::Null
        } else {
            Stdio::Piped
        };
        let streams = [stdin, stdio(request.stdout), stdio(request.stderr)];
        interrupt.check()?;
        let child = match launch::spawn(&command, streams, Group::Own, request.grace) {
            Ok(child) => child,
            Err(error) => {
                return Ok(Err(ProcessError::launch(&command, &request.argv[0], error)));
            }
        };
        let started = Instant::now();
        let mut owned = OwnedChild::new(child, request.grace);
        let mut stdin = owned.child.stdin.take();
        let mut stdout = owned.child.stdout.take();
        let mut stderr = owned.child.stderr.take();
        let mut capture = Capture {
            input_len: request.input.len(),
            stdout_mode: request.stdout,
            stderr_mode: request.stderr,
            ..Capture::default()
        };
        // The child is reaped only once the call is complete. Until then its
        // group ID is still its own, and a failed call can kill the group.
        let mut exited = None;
        let mut configured = false;
        let outcome = (|| -> mlua::Result<Result<(), ProcessError>> {
            for fd in [
                stdin.as_ref().map(AsFd::as_fd),
                stdout.as_ref().map(AsFd::as_fd),
                stderr.as_ref().map(AsFd::as_fd),
            ]
            .into_iter()
            .flatten()
            {
                if let Err(error) = nonblocking(&fd) {
                    return Ok(Err(ProcessError::io("io", error)));
                }
            }
            configured = true;
            loop {
                interrupt.check()?;
                let remaining = request.limit - capture.stdout.len() - capture.stderr.len();
                if let Err(failure) = read(&mut stdout, &mut capture.stdout, remaining) {
                    return Ok(Err(failure));
                }
                let remaining = request.limit - capture.stdout.len() - capture.stderr.len();
                if let Err(failure) = read(&mut stderr, &mut capture.stderr, remaining) {
                    return Ok(Err(failure));
                }
                if let Some(writer) = stdin.as_mut() {
                    let end = (capture.written + PIPE_CHUNK).min(request.input.len());
                    match writer.write(&request.input[capture.written..end]) {
                        Ok(0) => {
                            stdin = None;
                        }
                        Ok(n) => {
                            capture.written += n;
                            if capture.written == request.input.len() {
                                stdin = None;
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
                            stdin = None;
                        }
                        Err(error)
                            if matches!(
                                error.kind(),
                                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                            ) => {}
                        Err(error) => return Ok(Err(ProcessError::io("io", error))),
                    }
                }
                if exited.is_none() {
                    match owned.has_exited() {
                        Ok(true) => {
                            exited = Some(Instant::now());
                            stdin = None;
                        }
                        Ok(false) => {}
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        Err(error) => return Ok(Err(ProcessError::io("io", error))),
                    }
                }
                let complete = exited.is_some() && stdout.is_none() && stderr.is_none();
                let wait = match poll_interval(complete, request.timeout, started.elapsed()) {
                    Ok(Some(wait)) => wait,
                    Ok(None) => match owned.wait() {
                        Ok(exit) => {
                            status(&mut capture, exit);
                            return Ok(Ok(()));
                        }
                        Err(error) => return Ok(Err(ProcessError::io("io", error))),
                    },
                    Err(error) => return Ok(Err(error)),
                };
                if exited.is_some_and(|time| time.elapsed() >= DRAIN) {
                    return Ok(Err(ProcessError::new(
                        "pipe-open-after-exit",
                        "output pipes stayed open after direct-child exit",
                    )));
                }
                let mut fds = Vec::with_capacity(3);
                if let Some(pipe) = &stdout {
                    fds.push(PollFd::new(pipe, PollFlags::IN));
                }
                if let Some(pipe) = &stderr {
                    fds.push(PollFd::new(pipe, PollFlags::IN));
                }
                if let Some(pipe) = &stdin {
                    fds.push(PollFd::new(pipe, PollFlags::OUT));
                }
                let wait = Timespec::try_from(InterruptHandle::bound_wait(wait))
                    .expect("process poll interval fits Timespec");
                if let Err(error) = poll(&mut fds, Some(&wait))
                    && error != rustix::io::Errno::INTR
                {
                    return Ok(Err(ProcessError::io("io", error.into())));
                }
            }
        })();
        if matches!(outcome, Ok(Ok(()))) {
            return Ok(Ok(capture));
        }

        // A failed call stops the background processes too, even when the
        // direct child has ended. Never signal a reaped child/group. An exited
        // but unreaped PID remains owned, so group signalling cannot hit a
        // recycled root identity.
        drop(stdin);
        let mut cleanup = Vec::new();
        if !owned.reaped {
            let stopped = owned.stop(|| {
                drain(
                    &mut stdout,
                    &mut capture.stdout,
                    capture.stderr.len(),
                    request.limit,
                );
                drain(
                    &mut stderr,
                    &mut capture.stderr,
                    capture.stdout.len(),
                    request.limit,
                );
            });
            if let Err(error) = stopped {
                cleanup.push(error.to_string());
                // A program of another user can go on, and would wait for a
                // reader when it writes.
                stdout = None;
                stderr = None;
            }
            match owned.wait() {
                Ok(exit) => status(&mut capture, exit),
                Err(error) => cleanup.push(format!("reap: {error}")),
            }
        }
        // Preserve currently available bytes without waiting for descendant EOF.
        // The total retained bytes remain bounded even on this failure path.
        for _ in 0..(request.limit / PIPE_CHUNK + 2) {
            if !configured {
                break;
            }
            let before = capture.stdout.len() + capture.stderr.len();
            let remaining = request.limit - capture.stdout.len() - capture.stderr.len();
            let first = read(&mut stdout, &mut capture.stdout, remaining);
            let remaining = request.limit - capture.stdout.len() - capture.stderr.len();
            let second = read(&mut stderr, &mut capture.stderr, remaining);
            for result in [first, second] {
                if let Err(failure) = result
                    && failure.kind != "output-limit"
                {
                    cleanup.push(failure.message);
                }
            }
            if capture.stdout.len() + capture.stderr.len() == before {
                break;
            }
        }
        match outcome {
            Err(error) => Err(if cleanup.is_empty() {
                error
            } else {
                error.context(format!("process cleanup: {}", cleanup.join("; ")))
            }),
            Ok(Err(mut failure)) => {
                if !cleanup.is_empty() {
                    failure
                        .message
                        .push_str(&format!("; cleanup: {}", cleanup.join("; ")));
                }
                failure.partial = Some(Box::new(capture));
                Ok(Err(failure))
            }
            Ok(Ok(())) => unreachable!(),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_deadline_prints_the_digits_of_its_seconds() {
            for seconds in ["10", "0.5", "1.118", "0.000000001"] {
                let timeout = Duration::from_secs_f64(seconds.parse().unwrap());
                assert_eq!(seconds_text(timeout), seconds);
            }
        }

        #[test]
        fn completion_observed_on_the_final_poll_takes_precedence() {
            let budget = Duration::from_millis(8);
            assert_eq!(
                poll_interval(false, Some(budget), Duration::ZERO).unwrap(),
                Some(budget)
            );
            assert_eq!(poll_interval(true, Some(budget), budget).unwrap(), None);
            assert_eq!(
                poll_interval(false, Some(budget), budget).unwrap_err().kind,
                "timeout"
            );
        }
    }
}
