use super::{OwnedChild, PIPE_CHUNK, command, nonblocking};
use crate::{
    InterruptHandle,
    process::{Operation, ProcessError, Request, exit_table},
    task_resources::ResourceOwner,
};
use std::{
    io::{self, Read, Write},
    os::{fd::AsFd, unix::process::ExitStatusExt},
    process::{Child, Stdio},
    sync::{Arc, Mutex},
};

use mlua::{AnyUserData, Error, ErrorContext, Function, Lua, LuaString, Table};

#[derive(Clone, Default)]
struct LiveChild(Arc<Mutex<Option<OwnedChild>>>);

fn io_error(error: io::Error) -> Error {
    Error::external(ProcessError::io("io", error).for_spawn())
}

fn would_retry(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

impl LiveChild {
    fn access<T>(
        &self,
        operation: impl FnOnce(&mut OwnedChild) -> mlua::Result<T>,
    ) -> mlua::Result<T> {
        let mut state = self.0.lock().unwrap();
        let child = state
            .as_mut()
            .ok_or_else(|| Operation::Spawn.invalid("child scope has closed"))?;
        operation(child)
    }

    fn close(&self) -> mlua::Result<()> {
        let Some(mut child) = self.0.lock().unwrap().take() else {
            return Ok(());
        };
        child.child.stdin.take();
        child.child.stdout.take();
        child.child.stderr.take();
        if child.reaped {
            return Ok(());
        }
        let killed = child.kill().map_err(io_error);
        let waited = child.wait().map(|_| ()).map_err(io_error);
        match (killed, waited) {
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
                return Err(Operation::Spawn.invalid(format!(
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
                    Err(error) => Err(io_error(error)),
                }
            })?;
            // nil means would block. An empty string is EOF.
            received
                .map(|count| lua.create_string(&buffer[..count]))
                .transpose()
        })
    }

    fn table(&self, lua: &Lua, pid: u32) -> mlua::Result<Table> {
        let table = lua.create_table()?;
        table.raw_set("pid", pid)?;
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
                    .ok_or_else(|| Operation::Spawn.invalid("stdin offset is out of range"))?;
                writer.access(|child| {
                    let stdin = child
                        .child
                        .stdin
                        .as_mut()
                        .ok_or_else(|| Operation::Spawn.invalid("child stdin has closed"))?;
                    if remaining.is_empty() {
                        return Ok(0);
                    }
                    match stdin.write(&remaining[..remaining.len().min(PIPE_CHUNK)]) {
                        Ok(0) => {
                            Err(Operation::Spawn.invalid("child stdin stopped accepting input"))
                        }
                        Ok(count) => Ok(count),
                        Err(error) if would_retry(&error) => Ok(0),
                        Err(error) => Err(io_error(error)),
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
        let waiter = self.clone();
        table.raw_set(
            "try_wait",
            lua.create_function(move |lua, ()| {
                let status = waiter.access(|child| match child.try_wait() {
                    Ok(Some(status)) => {
                        child.child.stdin.take();
                        Ok(Some(status))
                    }
                    Ok(None) => Ok(None),
                    Err(error) if would_retry(&error) => Ok(None),
                    Err(error) => Err(io_error(error)),
                })?;
                status
                    .map(|status| exit_table(lua, status.code(), status.signal()))
                    .transpose()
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
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let mut command = command(&request).map_err(|error| Error::external(error.for_spawn()))?;
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let handle = LiveChild::default();
    let cleanup = handle.clone();
    // Attach ownership before spawning. Rust owns the child locally until
    // every pipe and Lua handle has been prepared.
    owner.register(move || cleanup.close())?;
    interrupt.check()?;
    let child = OwnedChild::new(
        command
            .spawn()
            .map_err(|error| Error::external(ProcessError::io("spawn", error).for_spawn()))?,
    );
    for fd in [
        child.child.stdin.as_ref().map(AsFd::as_fd),
        child.child.stdout.as_ref().map(AsFd::as_fd),
        child.child.stderr.as_ref().map(AsFd::as_fd),
    ]
    .into_iter()
    .flatten()
    {
        nonblocking(&fd).map_err(io_error)?;
    }
    let result = handle.table(lua, child.child.id())?;
    *handle.0.lock().unwrap() = Some(child);
    Ok(result)
}
