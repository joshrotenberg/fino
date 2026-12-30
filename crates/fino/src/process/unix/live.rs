use super::{
    OwnedChild, PIPE_CHUNK, command, drain,
    launch::{self, Child, Group, Stdio},
    nonblocking,
};
use crate::{
    InterruptHandle,
    process::{Operation, ProcessError, Request, exit_table},
    task_resources::ResourceOwner,
};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::{fd::AsFd, unix::process::ExitStatusExt},
    process::{ChildStdout, Command},
    sync::{Arc, Mutex},
};

use mlua::{AnyUserData, Error, ErrorContext, Function, Lua, LuaString, Table, Value};
use rustix::process::Signal;

#[derive(Clone)]
pub(super) struct LiveChild {
    child: Arc<Mutex<Option<OwnedChild>>>,
    /// A child's terminal, to read from while the child has time to end.
    terminal: Arc<Mutex<Option<File>>>,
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
            terminal: Arc::default(),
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
        self.table(lua, child.child.id())
    }

    pub(super) fn drain_terminal(&self, terminal: File) {
        *self.terminal.lock().unwrap() = Some(terminal);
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

    fn close(&self) -> mlua::Result<()> {
        // Closed on every return, or the terminal would not hang up.
        let mut terminal = self.terminal.lock().unwrap().take();
        let Some(mut child) = self.child.lock().unwrap().take() else {
            return Ok(());
        };
        child.child.stdin.take();
        if child.reaped {
            return Ok(());
        }
        let stopped = child
            .stop(|child| {
                drain(&mut child.stdout, &mut Vec::new(), 0, 0);
                drain(&mut child.stderr, &mut Vec::new(), 0, 0);
                drain(&mut terminal, &mut Vec::new(), 0, 0);
            })
            .map_err(|error| io_error(self.operation, error));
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
                        *pipe = None;
                        Ok(Some(0))
                    }
                    Ok(count) => Ok(Some(count)),
                    Err(error) if would_retry(&error) => Ok(None),
                    Err(error) => Err(io_error(handle.operation, error)),
                }
            })?;
            // nil means would block. An empty string is EOF.
            received
                .map(|count| lua.create_string(&buffer[..count]))
                .transpose()
        })
    }

    pub(super) fn control_table(&self, lua: &Lua, pid: u32) -> mlua::Result<Table> {
        let table = lua.create_table()?;
        table.raw_set("pid", pid)?;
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
                    child.signal_group(signal).map_err(|error| {
                        Error::external(
                            ProcessError::io("signal", error.into()).for_operation(operation),
                        )
                    })
                })
            })?,
        )?;
        let waiter = self.clone();
        table.raw_set(
            "try_wait",
            lua.create_function(move |lua, ()| {
                let status = waiter.access(|child| match child.try_wait() {
                    Ok(status) => Ok(status),
                    Err(error) if would_retry(&error) => Ok(None),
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
            self.reader(lua, |child| &mut child.stdout)?,
        )?;
        table.raw_set(
            "try_read_stderr",
            self.reader(lua, |child| &mut child.stderr)?,
        )?;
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
                        Err(error) if would_retry(&error) => Ok(0),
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

pub(in crate::process) fn spawn_pipeline(
    lua: &Lua,
    owner: AnyUserData,
    requests: Vec<Request>,
    interrupt: &InterruptHandle,
) -> mlua::Result<Table> {
    let operation = Operation::Pipeline;
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let result = lua.create_table_with_capacity(requests.len(), 0)?;
    let mut pending = Vec::with_capacity(requests.len());
    let mut upstream = None;

    for (index, request) in requests.iter().enumerate() {
        let command =
            command(request).map_err(|error| Error::external(error.for_operation(operation)))?;
        let stdin = upstream.take().map_or(Stdio::Piped, |output: ChildStdout| {
            Stdio::File(output.into())
        });
        let streams = [stdin, Stdio::Piped, Stdio::Piped];
        let handle = LiveChild::register(&owner, operation)?;
        let mut child = start(&command, request, streams, Group::Own, operation, interrupt)
            .map_err(|error| error.context(format!("pipeline stage {}", index + 1)))?;
        if index + 1 < requests.len() {
            // Hand off the blocking pipe before configuring the host-facing ends.
            upstream = Some(child.child.stdout.take().expect("piped stdout"));
        }
        result.raw_set(index + 1, handle.prepare(lua, &child)?)?;
        pending.push((handle, child));
    }

    // A partial launch leaves every started child owned by the Rust stack.
    for (handle, child) in pending {
        handle.attach(child);
    }
    result.set_readonly(true);
    Ok(result)
}
