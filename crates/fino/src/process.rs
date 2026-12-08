//! Synchronous subprocess capture/inherited output; no terminal or Lua callback ownership.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use mlua::{Lua, MultiValue, Table, Value};

use crate::InterruptHandle;

const DEFAULT_OUTPUT: usize = 1024 * 1024;
const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Default)]
enum OutputMode {
    #[default]
    Capture,
    Inherit,
}

impl OutputMode {
    fn parse(value: Value, label: &str) -> mlua::Result<Self> {
        match text(value, label)?.as_str() {
            "capture" => Ok(Self::Capture),
            "inherit" => Ok(Self::Inherit),
            _ => Err(invalid(format!("{label} must be capture or inherit"))),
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
    stdout: OutputMode,
    stderr: OutputMode,
}

fn invalid(message: impl Into<String>) -> mlua::Error {
    mlua::Error::runtime(format!("ctx.process.run: {}", message.into()))
}

fn text(value: Value, label: &str) -> mlua::Result<String> {
    let Value::String(value) = value else {
        return Err(invalid(format!("{label} must be a string")));
    };
    let value = value
        .to_str()
        .map_err(|_| invalid(format!("{label} must be UTF-8")))?
        .to_owned();
    if value.contains('\0') {
        return Err(invalid(format!("{label} contains NUL")));
    }
    Ok(value)
}

impl Request {
    fn parse(args: MultiValue) -> mlua::Result<Self> {
        if args.is_empty() || args.len() > 2 {
            return Err(invalid("expected argv and optional options table"));
        }
        let Value::Table(argv) = &args[0] else {
            return Err(invalid("argv must be a dense string sequence"));
        };
        // Table::pairs uses raw lua_next, not __pairs/__index/__len.
        let mut entries = BTreeMap::new();
        for pair in argv.pairs::<Value, Value>() {
            let (key, value) = pair?;
            let Value::Integer(index) = key else {
                return Err(invalid("argv keys must be positive integers"));
            };
            if index < 1 {
                return Err(invalid("argv keys must be positive integers"));
            }
            entries.insert(index, text(value, "argv entry")?);
        }
        if entries.is_empty()
            || entries.keys().copied().ne(1..=entries.len() as i64)
            || entries[&1].is_empty()
        {
            return Err(invalid("argv must be dense with a nonempty executable"));
        }
        let mut request = Self {
            argv: entries.into_values().collect(),
            cwd: None,
            env: Vec::new(),
            input: Vec::new(),
            limit: DEFAULT_OUTPUT,
            timeout: None,
            stdout: OutputMode::Capture,
            stderr: OutputMode::Capture,
        };
        let options = match args.get(1) {
            None | Some(Value::Nil) => return Ok(request),
            Some(Value::Table(table)) => table,
            _ => return Err(invalid("options must be a table")),
        };
        for pair in options.pairs::<Value, Value>() {
            let (key, value) = pair?;
            match text(key, "option key")?.as_str() {
                "cwd" => {
                    let cwd = text(value, "cwd")?;
                    if cwd.is_empty() {
                        return Err(invalid("cwd must be nonempty"));
                    }
                    request.cwd = Some(cwd.into());
                }
                "env" => {
                    let Value::Table(env) = value else {
                        return Err(invalid("env must be a table"));
                    };
                    for pair in env.pairs::<Value, Value>() {
                        let (key, value) = pair?;
                        let key = text(key, "environment key")?;
                        if key.is_empty() || key.contains('=') {
                            return Err(invalid("invalid environment key"));
                        }
                        let value = match value {
                            Value::Boolean(false) => None,
                            value => Some(text(value, "environment value")?),
                        };
                        request.env.push((key, value));
                    }
                }
                "input" => {
                    let Value::String(input) = value else {
                        return Err(invalid("input must be a byte string"));
                    };
                    if input.as_bytes().len() > MAX_BYTES {
                        return Err(invalid("input exceeds 16 MiB"));
                    }
                    request.input = input.as_bytes().to_vec();
                }
                "max-output" => {
                    let Value::Integer(limit) = value else {
                        return Err(invalid("max-output must be an integer"));
                    };
                    if !(1..=MAX_BYTES as i64).contains(&limit) {
                        return Err(invalid("max-output must be between 1 byte and 16 MiB"));
                    }
                    request.limit = limit as usize;
                }
                "timeout-ms" => match value {
                    Value::Integer(ms) if ms > 0 => {
                        request.timeout = Some(Duration::from_millis(ms as u64));
                    }
                    _ => return Err(invalid("timeout-ms must be a positive integer")),
                },
                "stdout" => request.stdout = OutputMode::parse(value, "stdout")?,
                "stderr" => request.stderr = OutputMode::parse(value, "stderr")?,
                key => return Err(invalid(format!("unknown option {key}"))),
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
        let table = lua.create_table()?;
        table.raw_set("success", self.code == Some(0))?;
        table.raw_set(
            "status",
            self.code.or_else(|| self.signal.map(|sig| 128 + sig)),
        )?;
        table.raw_set("signal", self.signal)?;
        if matches!(self.stdout_mode, OutputMode::Capture) {
            table.raw_set("stdout", lua.create_string(self.stdout)?)?;
        }
        if matches!(self.stderr_mode, OutputMode::Capture) {
            table.raw_set("stderr", lua.create_string(self.stderr)?)?;
        }
        table.raw_set("stdin-bytes", self.written)?;
        table.raw_set("stdin-complete", self.written == self.input_len)?;
        Ok(table)
    }
}

/// Failure to start or complete a process call, including an expired deadline.
/// A normal nonzero exit is a process result.
pub struct ProcessError {
    pub kind: &'static str,
    message: String,
    pub os_code: Option<i32>,
    partial: Option<Box<Capture>>,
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
        }
    }

    #[cfg(unix)]
    fn io(kind: &'static str, error: std::io::Error) -> Self {
        Self {
            os_code: error.raw_os_error(),
            ..Self::new(kind, error.to_string())
        }
    }
}

impl std::fmt::Display for ProcessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ctx.process.run: {}: {}", self.kind, self.message)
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
    module.raw_set(
        "run",
        lua.create_function(move |lua, args: MultiValue| {
            let request = Request::parse(args)?;
            interrupt.run(|| {
                execute(request, &interrupt)?
                    .map_err(mlua::Error::external)?
                    .table(lua)
            })
        })?,
    )?;
    Ok(module)
}

#[cfg(not(unix))]
fn execute(_: Request, _: &InterruptHandle) -> mlua::Result<Result<Capture, ProcessError>> {
    Ok(Err(ProcessError::new(
        "unsupported",
        "process execution currently requires Unix",
    )))
}

#[cfg(unix)]
use unix::execute;

#[cfg(unix)]
mod unix {
    use super::*;
    use std::io::{self, Read, Write};
    use std::os::fd::AsFd;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::time::Instant;

    use mlua::ErrorContext;
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    use rustix::process::{Pid, Signal, kill_process_group};

    const DRAIN: Duration = Duration::from_millis(250);
    const TICK: Duration = Duration::from_millis(10);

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
                format!("exceeded {} ms deadline", timeout.as_millis()),
            ));
        }
        Ok(Some(TICK.min(remaining)))
    }

    struct OwnedChild {
        child: Child,
        reaped: bool,
    }

    impl OwnedChild {
        fn kill(&mut self) -> io::Result<()> {
            if self.reaped {
                return Ok(());
            }
            let pid = Pid::from_raw(self.child.id() as i32).expect("spawned child PID");
            match kill_process_group(pid, Signal::KILL) {
                Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
                Err(error) => {
                    // Preserve the group error even if direct-child fallback succeeds.
                    let fallback = self.child.kill();
                    Err(io::Error::other(format!(
                        "group kill: {error}; direct-child fallback: {fallback:?}"
                    )))
                }
            }
        }

        fn wait(&mut self) -> io::Result<ExitStatus> {
            loop {
                match self.child.wait() {
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    result => {
                        if result.is_ok() {
                            self.reaped = true;
                        }
                        return result;
                    }
                }
            }
        }
    }

    impl Drop for OwnedChild {
        fn drop(&mut self) {
            if !self.reaped {
                let _ = self.kill();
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
            OutputMode::Capture => Stdio::piped(),
            OutputMode::Inherit => Stdio::inherit(),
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
        let mut buffer = [0; 8192];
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
                        "combined output exceeded max-output",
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

    pub(super) fn execute(
        request: Request,
        interrupt: &InterruptHandle,
    ) -> mlua::Result<Result<Capture, ProcessError>> {
        let mut command = Command::new(&request.argv[0]);
        if let Some(cwd) = &request.cwd {
            command.current_dir(cwd);
        }
        if request.argv[0].contains('/') && !std::path::Path::new(&request.argv[0]).is_absolute() {
            let cwd = if let Some(cwd) = request.cwd.as_ref().filter(|cwd| cwd.is_absolute()) {
                cwd.clone()
            } else {
                match std::env::current_dir() {
                    Ok(cwd) => cwd.join(
                        request
                            .cwd
                            .as_deref()
                            .unwrap_or_else(|| std::path::Path::new(".")),
                    ),
                    Err(error) => return Ok(Err(ProcessError::io("spawn", error))),
                }
            };
            command = Command::new(cwd.join(&request.argv[0]));
            if let Some(cwd) = &request.cwd {
                command.current_dir(cwd);
            }
        }
        command
            .args(&request.argv[1..])
            .process_group(0)
            .stdin(if request.input.is_empty() {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stdout(stdio(request.stdout))
            .stderr(stdio(request.stderr));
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
        interrupt.check()?;
        let child = match command.spawn() {
            Ok(child) => child,
            Err(error) => return Ok(Err(ProcessError::io("spawn", error))),
        };
        let started = Instant::now();
        let mut owned = OwnedChild {
            child,
            reaped: false,
        };
        let mut stdin = owned.child.stdin.take();
        let mut stdout = owned.child.stdout.take();
        let mut stderr = owned.child.stderr.take();
        let mut capture = Capture {
            input_len: request.input.len(),
            stdout_mode: request.stdout,
            stderr_mode: request.stderr,
            ..Capture::default()
        };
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
                    let end = (capture.written + 8192).min(request.input.len());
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
                if !owned.reaped {
                    match owned.child.try_wait() {
                        Ok(Some(exit)) => {
                            owned.reaped = true;
                            status(&mut capture, exit);
                            exited = Some(Instant::now());
                            stdin = None;
                        }
                        Ok(None) => {}
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        Err(error) => return Ok(Err(ProcessError::io("io", error))),
                    }
                }
                let complete = owned.reaped && stdout.is_none() && stderr.is_none();
                let wait = match poll_interval(complete, request.timeout, started.elapsed()) {
                    Ok(Some(wait)) => wait,
                    Ok(None) => return Ok(Ok(())),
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
                let wait = Timespec::try_from(wait).expect("process poll interval fits Timespec");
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

        // Never signal a reaped child/group. An exited but unreaped PID remains
        // owned, so group signalling cannot hit a recycled root identity.
        drop(stdin);
        let mut cleanup = Vec::new();
        if !owned.reaped {
            if let Err(error) = owned.kill() {
                cleanup.push(error.to_string());
            }
            match owned.wait() {
                Ok(exit) => status(&mut capture, exit),
                Err(error) => cleanup.push(format!("reap: {error}")),
            }
        }
        // Preserve currently available bytes without waiting for descendant EOF.
        // The total retained bytes remain bounded even on this failure path.
        for _ in 0..(request.limit / 8192 + 2) {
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
