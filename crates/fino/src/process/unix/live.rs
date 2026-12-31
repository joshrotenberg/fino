use super::{
    OwnedChild, PIPE_CHUNK, command,
    launch::{self, Child, Group, Stdio},
    nonblocking,
};
use crate::{
    InterruptHandle,
    event_loop::{Direction, Watch},
    process::{Operation, ProcessError, Request, exit_table},
    task_resources::ResourceOwner,
};
use std::{
    cell::RefCell,
    io::{self, Read, Write},
    os::{fd::AsFd, unix::process::ExitStatusExt},
    process::{ChildStdout, Command},
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

use mlua::{AnyUserData, Error, ErrorContext, Function, Lua, LuaString, Table, Value};
use rustix::process::Signal;

/// Wakes the task that waits for the child to exit.
struct ExitWatch {
    // Declared first, so the watch ends before the descriptor closes.
    watch: Watch,
    #[cfg(target_os = "linux")]
    _process: std::os::fd::OwnedFd,
}

impl ExitWatch {
    /// Linux reports a child's exit through a process descriptor. Elsewhere
    /// the task polls `try_wait`.
    #[cfg(target_os = "linux")]
    fn new(pid: u32) -> Option<Self> {
        use rustix::process::{Pid, PidfdFlags, pidfd_open};

        let process = pidfd_open(Pid::from_raw(pid as i32)?, PidfdFlags::empty()).ok()?;
        let watch = Watch::new(&process, Direction::Read)?;
        Some(Self {
            watch,
            _process: process,
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn new(_pid: u32) -> Option<Self> {
        None
    }
}

/// Readiness of the child's descriptors. Each watch is dropped in the host
/// call that closes its descriptor.
#[derive(Default)]
struct Watches {
    stdin: Option<Watch>,
    stdout: Option<Watch>,
    stderr: Option<Watch>,
    exit: Option<ExitWatch>,
}

type WatchSlot = fn(&mut Watches) -> &mut Option<Watch>;

#[derive(Clone)]
pub(super) struct LiveChild {
    child: Arc<Mutex<Option<OwnedChild>>>,
    watches: Rc<RefCell<Watches>>,
    operation: Operation,
}

pub(super) fn io_error(operation: Operation, error: io::Error) -> Error {
    Error::external(ProcessError::io("io", error).for_operation(operation))
}

pub(super) fn would_retry(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

impl LiveChild {
    pub(super) fn register(owner: &ResourceOwner, operation: Operation) -> mlua::Result<Self> {
        let handle = Self {
            child: Arc::default(),
            watches: Rc::default(),
            operation,
        };
        let cleanup = handle.clone();
        owner.register(move || cleanup.close())?;
        Ok(handle)
    }

    fn prepare(&self, lua: &Lua, child: &OwnedChild) -> mlua::Result<Table> {
        for fd in [
            child.child.stdin.as_ref().map(AsFd::as_fd),
            child.child.stdout.as_ref().map(AsFd::as_fd),
            child.child.stderr.as_ref().map(AsFd::as_fd),
        ]
        .into_iter()
        .flatten()
        {
            nonblocking(&fd).map_err(|error| io_error(self.operation, error))?;
        }
        {
            let mut watches = self.watches.borrow_mut();
            let pipes = &child.child;
            watches.stdin =
                (pipes.stdin.as_ref()).and_then(|pipe| Watch::new(pipe, Direction::Write));
            watches.stdout =
                (pipes.stdout.as_ref()).and_then(|pipe| Watch::new(pipe, Direction::Read));
            watches.stderr =
                (pipes.stderr.as_ref()).and_then(|pipe| Watch::new(pipe, Direction::Read));
        }
        self.table(lua, child.child.id())
    }

    pub(super) fn attach(self, child: OwnedChild) {
        *self.child.lock().unwrap() = Some(child);
    }

    fn access<T>(
        &self,
        operation: impl FnOnce(&mut OwnedChild) -> mlua::Result<T>,
    ) -> mlua::Result<T> {
        let mut state = self.child.lock().unwrap();
        let child = state
            .as_mut()
            .ok_or_else(|| self.operation.invalid("child scope has closed"))?;
        operation(child)
    }

    /// The child was reaped, which also closed its stdin.
    fn reaped(&self) {
        let mut watches = self.watches.borrow_mut();
        watches.stdin = None;
        watches.exit = None;
    }

    /// Begin the child's grace period before its turn to be stopped.
    fn ask(&self) {
        *self.watches.borrow_mut() = Watches::default();
        if let Some(child) = self.child.lock().unwrap().as_mut() {
            child.ask();
        }
    }

    /// See [`OwnedChild::ending`].
    fn ending(&self) -> Option<Duration> {
        self.child.lock().unwrap().as_mut()?.ending()
    }

    fn close(&self) -> mlua::Result<()> {
        *self.watches.borrow_mut() = Watches::default();
        let Some(mut child) = self.child.lock().unwrap().take() else {
            return Ok(());
        };
        if child.reaped {
            return Ok(());
        }
        let stopped = child
            .stop(|| ())
            .map_err(|error| io_error(self.operation, error));
        // Nobody reads from here on. A child that could not be killed, as one
        // of another user, would wait for that when it writes.
        child.child.stdout.take();
        child.child.stderr.take();
        let waited = child
            .wait()
            .map(|_| ())
            .map_err(|error| io_error(self.operation, error));
        match (stopped, waited) {
            (Err(error), Err(reap)) => Err(error.context(format!("reap: {reap}"))),
            (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
            (Ok(()), Ok(())) => Ok(()),
        }
    }

    fn reader<P: Read + 'static>(
        &self,
        lua: &Lua,
        pipe: fn(&mut Child) -> &mut Option<P>,
        watch: WatchSlot,
    ) -> mlua::Result<Function> {
        let handle = self.clone();
        lua.create_function(move |lua, limit: Option<usize>| {
            let limit = limit.unwrap_or(PIPE_CHUNK);
            if !(1..=PIPE_CHUNK).contains(&limit) {
                return Err(handle.operation.invalid(format!(
                    "read size must be between 1 and {PIPE_CHUNK} bytes"
                )));
            }
            let mut buffer = [0; PIPE_CHUNK];
            let received = handle.access(|child| {
                let pipe = pipe(&mut child.child);
                let Some(reader) = pipe.as_mut() else {
                    return Ok(Some(0));
                };
                match reader.read(&mut buffer[..limit]) {
                    Ok(0) => {
                        *watch(&mut handle.watches.borrow_mut()) = None;
                        *pipe = None;
                        Ok(Some(0))
                    }
                    Ok(count) => Ok(Some(count)),
                    Err(error) if would_retry(&error) => {
                        handle.stalled(watch, &error);
                        Ok(None)
                    }
                    Err(error) => Err(io_error(handle.operation, error)),
                }
            })?;
            // nil means would block. An empty string is EOF.
            received
                .map(|count| lua.create_string(&buffer[..count]))
                .transpose()
        })
    }

    /// A read or write returned without blocking in the kernel. Wake the
    /// waiting task to repeat it, since the loop has no change to report.
    fn stalled(&self, watch: WatchSlot, error: &io::Error) {
        if error.kind() != io::ErrorKind::WouldBlock
            && let Some(watch) = watch(&mut self.watches.borrow_mut())
        {
            watch.retry();
        }
    }

    pub(super) fn control_table(&self, lua: &Lua, pid: u32) -> mlua::Result<Table> {
        let table = lua.create_table()?;
        table.raw_set("pid", pid)?;
        if let Some(exit) = ExitWatch::new(pid) {
            table.raw_set("exited", exit.watch.readable())?;
            self.watches.borrow_mut().exit = Some(exit);
        }
        let signaller = self.clone();
        table.raw_set(
            "signal",
            lua.create_function(move |_, name: Value| {
                let operation = signaller.operation;
                let name = operation.text(name, "signal name")?;
                let signal = match name.as_str() {
                    "HUP" => Signal::HUP,
                    "INT" => Signal::INT,
                    "QUIT" => Signal::QUIT,
                    "KILL" => Signal::KILL,
                    "TERM" => Signal::TERM,
                    "USR1" => Signal::USR1,
                    "USR2" => Signal::USR2,
                    "STOP" => Signal::STOP,
                    "CONT" => Signal::CONT,
                    _ => return Err(operation.invalid(format!("unsupported signal {name:?}"))),
                };
                InterruptHandle::check_active()?;
                signaller.access(|child| {
                    let sent = child.signal_group(signal).map_err(|error| {
                        Error::external(
                            ProcessError::io("signal", error.into()).for_operation(operation),
                        )
                    });
                    if child.reaped {
                        signaller.reaped();
                    }
                    sent
                })
            })?,
        )?;
        let waiter = self.clone();
        table.raw_set(
            "try_wait",
            lua.create_function(move |lua, ()| {
                let status = waiter.access(|child| match child.try_wait() {
                    Ok(status) => {
                        if status.is_some() {
                            waiter.reaped();
                        }
                        Ok(status)
                    }
                    Err(error) if would_retry(&error) => {
                        if let Some(exit) = &waiter.watches.borrow().exit {
                            exit.watch.retry();
                        }
                        Ok(None)
                    }
                    Err(error) => Err(io_error(waiter.operation, error)),
                })?;
                status
                    .map(|status| exit_table(lua, status.code(), status.signal()))
                    .transpose()
            })?,
        )?;
        Ok(table)
    }

    fn table(&self, lua: &Lua, pid: u32) -> mlua::Result<Table> {
        let table = self.control_table(lua, pid)?;
        table.raw_set(
            "try_read_stdout",
            self.reader(
                lua,
                |child| &mut child.stdout,
                |watches| &mut watches.stdout,
            )?,
        )?;
        table.raw_set(
            "try_read_stderr",
            self.reader(
                lua,
                |child| &mut child.stderr,
                |watches| &mut watches.stderr,
            )?,
        )?;
        {
            let watches = self.watches.borrow();
            if let Some(watch) = &watches.stdin {
                table.raw_set("stdin_ready", watch.writable())?;
            }
            if let Some(watch) = &watches.stdout {
                table.raw_set("stdout_ready", watch.readable())?;
            }
            if let Some(watch) = &watches.stderr {
                table.raw_set("stderr_ready", watch.readable())?;
            }
        }
        let writer = self.clone();
        table.raw_set(
            "try_write",
            lua.create_function(move |_, (data, offset): (LuaString, usize)| {
                let bytes = data.as_bytes();
                let remaining = bytes
                    .get(offset..)
                    .ok_or_else(|| writer.operation.invalid("stdin offset is out of range"))?;
                writer.access(|child| {
                    let stdin = child
                        .child
                        .stdin
                        .as_mut()
                        .ok_or_else(|| writer.operation.invalid("child stdin has closed"))?;
                    if remaining.is_empty() {
                        return Ok(0);
                    }
                    match stdin.write(&remaining[..remaining.len().min(PIPE_CHUNK)]) {
                        Ok(0) => Err(writer
                            .operation
                            .invalid("child stdin stopped accepting input")),
                        Ok(count) => Ok(count),
                        Err(error) if would_retry(&error) => {
                            writer.stalled(|watches| &mut watches.stdin, &error);
                            Ok(0)
                        }
                        Err(error) => Err(io_error(writer.operation, error)),
                    }
                })
            })?,
        )?;
        let stdin = self.clone();
        table.raw_set(
            "close_stdin",
            lua.create_function(move |_, ()| {
                stdin.access(|child| {
                    stdin.watches.borrow_mut().stdin = None;
                    child.child.stdin.take();
                    Ok(())
                })
            })?,
        )?;
        table.set_readonly(true);
        Ok(table)
    }
}

pub(in crate::process) fn spawn(
    lua: &Lua,
    owner: AnyUserData,
    request: Request,
    interrupt: &InterruptHandle,
) -> mlua::Result<Table> {
    let operation = Operation::Spawn;
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let command =
        command(&request).map_err(|error| Error::external(error.for_operation(operation)))?;
    let handle = LiveChild::register(&owner, operation)?;
    let streams = [Stdio::Piped, Stdio::Piped, Stdio::Piped];
    let child = start(
        &command,
        &request,
        streams,
        Group::Own,
        operation,
        interrupt,
    )?;
    let result = handle.prepare(lua, &child)?;
    handle.attach(child);
    Ok(result)
}

pub(super) fn start(
    command: &Command,
    request: &Request,
    streams: [Stdio; 3],
    group: Group,
    operation: Operation,
    interrupt: &InterruptHandle,
) -> mlua::Result<OwnedChild> {
    interrupt.check()?;
    launch::spawn(command, streams, group, request.grace)
        .map(|child| OwnedChild::new(child, request.grace))
        .map_err(|error| {
            Error::external(
                ProcessError::launch(command, &request.argv[0], error).for_operation(operation),
            )
        })
}

/// The stages of a pipeline that is being started. After an error they use the
/// same time to end, and what is left is killed.
struct Pending(Vec<(LiveChild, OwnedChild)>);

impl Drop for Pending {
    fn drop(&mut self) {
        for (handle, child) in &mut self.0 {
            *handle.watches.borrow_mut() = Watches::default();
            child.ask();
        }
        while let Some(pause) = (self.0.iter_mut())
            .filter_map(|(_, child)| child.ending())
            .min()
        {
            std::thread::sleep(pause);
        }
        // The last one first. The end of a stage is the end of the next one's
        // input, which that one could take as complete.
        while self.0.pop().is_some() {}
    }
}

pub(in crate::process) fn spawn_pipeline(
    lua: &Lua,
    owner: AnyUserData,
    requests: Vec<Request>,
    interrupt: &InterruptHandle,
) -> mlua::Result<Table> {
    let operation = Operation::Pipeline;
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let result = lua.create_table_with_capacity(requests.len(), 0)?;
    let mut pending = Pending(Vec::with_capacity(requests.len()));
    let mut upstream = None;

    for (index, request) in requests.iter().enumerate() {
        let command =
            command(request).map_err(|error| Error::external(error.for_operation(operation)))?;
        let stdin = upstream.take().map_or(Stdio::Piped, |output: ChildStdout| {
            Stdio::File(output.into())
        });
        let streams = [stdin, Stdio::Piped, Stdio::Piped];
        let handle = LiveChild::register(&owner, operation)?;
        let child = start(&command, request, streams, Group::Own, operation, interrupt)
            .map_err(|error| error.context(format!("pipeline stage {}", index + 1)))?;
        pending.0.push((handle, child));
        let (handle, child) = pending.0.last_mut().expect("a stage was added");
        if index + 1 < requests.len() {
            // Hand off the blocking pipe before configuring the host-facing ends.
            upstream = Some(child.child.stdout.take().expect("piped stdout"));
        }
        result.raw_set(index + 1, handle.prepare(lua, child)?)?;
    }

    // A partial launch leaves every started child owned by the Rust stack.
    let mut stages = Vec::with_capacity(requests.len());
    for (handle, child) in pending.0.drain(..) {
        stages.push(handle.clone());
        handle.attach(child);
    }
    if requests.iter().any(|request| !request.grace.is_zero()) {
        // Cleanup runs in reverse order, so this comes first. A stage can end
        // by itself only when the one that writes to it ends too, so all of
        // them use the same time.
        owner.register(move || {
            stages.iter().for_each(LiveChild::ask);
            while let Some(pause) = stages.iter().filter_map(LiveChild::ending).min() {
                std::thread::sleep(pause);
            }
            Ok(())
        })?;
    }
    result.set_readonly(true);
    Ok(result)
}
