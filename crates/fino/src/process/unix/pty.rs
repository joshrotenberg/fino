use std::{
    cell::RefCell,
    collections::VecDeque,
    fs::File,
    io::{self, Read, Write},
    rc::Rc,
};

use mlua::{AnyUserData, Error, Lua, LuaString, Table, Value};
use rustix::{
    fs::{Mode, OFlags, open},
    io::Errno,
    pty::{grantpt, ptsname, unlockpt},
    termios::{Winsize, tcsetwinsize},
};

use super::{
    DRAIN_CHUNKS, PIPE_CHUNK, Relief, command,
    launch::{Group, Stdio},
    live::{LiveChild, io_error, start, would_retry},
};
use crate::{
    InterruptHandle,
    event_loop::{Direction, Watch},
    process::{Operation, Request},
    task_resources::ResourceOwner,
};

const OP: Operation = Operation::Pty;

/// How much unread output moves out of the way of a program that ends. Linux
/// keeps about as much in the kernel.
const UNREAD_LIMIT: usize = 64 * 1024;

/// A child's terminal as the script sees it.
struct Terminal {
    /// Output that has left the line, for the next reads.
    unread: VecDeque<u8>,
    /// Gone once Fino has hung up.
    line: Option<Line>,
    /// What came from the line since the program began to end.
    since_end: Option<usize>,
}

/// The controlling end of a child's terminal.
///
/// macOS throws unread output away 0.6 seconds after the last descriptor of
/// the program's side closes, and now and then a reader that is there in time
/// cannot get it either (#364). So Fino holds one open. The program then
/// cannot end before its output has been taken or Fino hangs up. Its end
/// closes the terminal, also with Fino's descriptor open.
struct Line {
    // Declared first, so the watch ends before the descriptor closes.
    watch: Option<Watch>,
    file: File,
    _held: Option<File>,
}

#[derive(Clone, Default)]
struct Master(Rc<RefCell<Option<Terminal>>>);

fn terminal_error(error: impl Into<io::Error>) -> Error {
    io_error(OP, error.into())
}

fn resize(file: &File, rows: u16, columns: u16) -> mlua::Result<()> {
    tcsetwinsize(
        file,
        Winsize {
            ws_row: rows,
            ws_col: columns,
            ws_xpixel: 0,
            ws_ypixel: 0,
        },
    )
    .map_err(terminal_error)
}

impl Terminal {
    fn line(&mut self) -> mlua::Result<&mut File> {
        let line = self.line.as_mut();
        line.map(|line| &mut line.file)
            .ok_or_else(|| OP.invalid("terminal has closed"))
    }

    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.line.is_some() && self.unread.is_empty() {
            self.take(buffer)
        } else {
            self.unread.read(buffer)
        }
    }

    fn take(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some(line) = &mut self.line else {
            return Ok(0);
        };
        let count = line.file.read(buffer)?;
        if let Some(taken) = &mut self.since_end {
            *taken += count;
        }
        Ok(count)
    }

    /// Move unread output aside, for later reads, until `limit` bytes wait.
    fn keep(&mut self, limit: usize) {
        let mut buffer = [0; PIPE_CHUNK];
        let before = self.unread.len();
        while self.unread.len() < limit {
            let room = PIPE_CHUNK.min(limit - self.unread.len());
            match self.take(&mut buffer[..room]) {
                Ok(count) if count > 0 => self.unread.extend(&buffer[..count]),
                _ => break,
            }
        }
        // A task that waits for the terminal has nothing left to see there.
        if self.unread.len() > before
            && let Some(Line {
                watch: Some(watch), ..
            }) = &self.line
        {
            watch.retry();
        }
    }

    /// Keep what a program that is ending has left on the line. That is a few
    /// kilobytes at most. More can only come from another process that goes on
    /// writing, and that one could hold up the end of the program for good.
    fn keep_rest(&mut self) {
        let taken = *self.since_end.get_or_insert(0);
        self.keep(self.unread.len() + UNREAD_LIMIT.saturating_sub(taken));
        if self.since_end >= Some(UNREAD_LIMIT) {
            self.line = None;
        }
    }

    fn discard(&mut self) {
        let mut buffer = [0; PIPE_CHUNK];
        // A program that never stops writing must not hold up the caller.
        for _ in 0..DRAIN_CHUNKS {
            if !matches!(self.take(&mut buffer), Ok(1..)) {
                break;
            }
        }
    }
}

impl Master {
    fn access<T>(
        &self,
        callback: impl FnOnce(&mut Terminal) -> mlua::Result<T>,
    ) -> mlua::Result<T> {
        let mut slot = self.0.borrow_mut();
        let terminal = slot
            .as_mut()
            .ok_or_else(|| OP.invalid("terminal scope has closed"))?;
        callback(terminal)
    }

    fn relieve(&self, relief: Relief) {
        let mut slot = self.0.borrow_mut();
        let Some(terminal) = slot.as_mut() else {
            return;
        };
        match relief {
            Relief::Keep => terminal.keep(UNREAD_LIMIT),
            Relief::KeepRest => terminal.keep_rest(),
            Relief::Discard => terminal.discard(),
            Relief::HangUp => *slot = None,
        }
    }

    /// A read or write returned without blocking in the kernel. Wake the
    /// waiting task to repeat it, since the loop has no change to report.
    fn stalled(&self, error: &io::Error) {
        if error.kind() != io::ErrorKind::WouldBlock
            && let Some(terminal) = &*self.0.borrow()
            && let Some(Line {
                watch: Some(watch), ..
            }) = &terminal.line
        {
            watch.retry();
        }
    }

    fn install(&self, lua: &Lua, table: &Table) -> mlua::Result<()> {
        let reader = self.clone();
        table.raw_set(
            "try_read",
            lua.create_function(move |lua, size: Option<usize>| {
                let size = size.unwrap_or(PIPE_CHUNK);
                if !(1..=PIPE_CHUNK).contains(&size) {
                    return Err(OP.invalid(format!(
                        "read size must be between 1 and {PIPE_CHUNK} bytes"
                    )));
                }
                let mut buffer = [0; PIPE_CHUNK];
                let mut stalled = None;
                let read = reader.access(|terminal| match terminal.read(&mut buffer[..size]) {
                    Ok(count) => Ok(Some(count)),
                    Err(error) if would_retry(&error) => {
                        stalled = Some(error);
                        Ok(None)
                    }
                    // Linux reports a hangup on the master as EIO after the
                    // slave has closed and its buffered output was drained.
                    Err(error)
                        if cfg!(target_os = "linux")
                            && error.raw_os_error() == Some(Errno::IO.raw_os_error()) =>
                    {
                        Ok(Some(0))
                    }
                    Err(error) => Err(terminal_error(error)),
                })?;
                if let Some(error) = &stalled {
                    reader.stalled(error);
                }
                read.map(|count| lua.create_string(&buffer[..count]))
                    .transpose()
            })?,
        )?;
        let writer = self.clone();
        table.raw_set(
            "try_write",
            lua.create_function(move |_, (data, offset): (LuaString, usize)| {
                let bytes = data.as_bytes();
                let remaining = bytes
                    .get(offset..)
                    .ok_or_else(|| OP.invalid("terminal write offset is out of range"))?;
                let mut stalled = None;
                let written = writer.access(|terminal| {
                    if remaining.is_empty() {
                        return Ok(0);
                    }
                    match terminal
                        .line()?
                        .write(&remaining[..remaining.len().min(PIPE_CHUNK)])
                    {
                        Ok(0) => Err(OP.invalid("terminal stopped accepting input")),
                        Ok(count) => Ok(count),
                        Err(error) if would_retry(&error) => {
                            stalled = Some(error);
                            Ok(0)
                        }
                        Err(error) => Err(terminal_error(error)),
                    }
                })?;
                if let Some(error) = &stalled {
                    writer.stalled(error);
                }
                Ok(written)
            })?,
        )?;
        let terminal = self.clone();
        table.raw_set(
            "resize",
            lua.create_function(move |_, (rows, columns): (Value, Value)| {
                let rows = OP.dimension(rows, "rows")?;
                let columns = OP.dimension(columns, "columns")?;
                terminal.access(|terminal| resize(terminal.line()?, rows, columns))
            })?,
        )?;
        Ok(())
    }
}

pub(in crate::process) fn spawn_pty(
    lua: &Lua,
    owner: AnyUserData,
    request: Request,
    interrupt: &InterruptHandle,
) -> mlua::Result<Table> {
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let master = Master::default();
    let cleanup = master.clone();
    // Cleanup runs in reverse order. Stop the child before closing the
    // master, since closing it can hang up the controlling terminal.
    owner.register(move || {
        cleanup.0.borrow_mut().take();
        Ok(())
    })?;
    let handle = LiveChild::register(&owner, OP)?;
    interrupt.check()?;

    // Open both descriptors close-on-exec so another spawn cannot inherit
    // either endpoint between its open and a separate fcntl call.
    let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
    let file = File::from(
        open("/dev/ptmx", flags | OFlags::NONBLOCK, Mode::empty()).map_err(terminal_error)?,
    );
    grantpt(&file).map_err(terminal_error)?;
    unlockpt(&file).map_err(terminal_error)?;
    let path = ptsname(&file, Vec::new()).map_err(terminal_error)?;
    let slave = File::from(open(path.as_c_str(), flags, Mode::empty()).map_err(terminal_error)?);
    resize(&slave, request.rows, request.columns)?;

    let held = if cfg!(target_os = "macos") {
        Some(slave.try_clone().map_err(terminal_error)?)
    } else {
        None
    };

    let launch = command(&request).map_err(|error| Error::external(error.for_operation(OP)))?;
    let streams = [
        Stdio::File(slave.try_clone().map_err(terminal_error)?.into()),
        Stdio::File(slave.try_clone().map_err(terminal_error)?.into()),
        Stdio::File(slave.into()),
    ];
    let watch = Watch::new(&file, Direction::Both);
    let signals = watch.as_ref().map(|it| (it.readable(), it.writable()));
    // The child needs it in place when it is dropped after an error below.
    *master.0.borrow_mut() = Some(Terminal {
        unread: VecDeque::new(),
        line: Some(Line {
            watch,
            file,
            _held: held,
        }),
        since_end: None,
    });
    let mut child = start(&launch, &request, streams, Group::Session, OP, interrupt)
        .inspect_err(|_| *master.0.borrow_mut() = None)?;
    let terminal = master.clone();
    child.terminal = Some(Box::new(move |relief| terminal.relieve(relief)));
    let result = handle.control_table(lua, child.child.id())?;
    if let Some((readable, writable)) = signals {
        result.raw_set("readable", readable)?;
        result.raw_set("writable", writable)?;
    }
    master.install(lua, &result)?;
    result.set_readonly(true);
    handle.attach(child);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A socket stands for the line, so nothing here depends on the platform or
    /// on the time at which a program ends.
    fn terminal() -> (Terminal, File) {
        let (line, program) = std::os::unix::net::UnixStream::pair().unwrap();
        line.set_nonblocking(true).unwrap();
        let terminal = Terminal {
            unread: VecDeque::new(),
            line: Some(Line {
                watch: None,
                file: std::os::fd::OwnedFd::from(line).into(),
                _held: None,
            }),
            since_end: None,
        };
        (terminal, std::os::fd::OwnedFd::from(program).into())
    }

    fn write(program: &mut File, sent: &mut Vec<u8>, count: usize) {
        let bytes: Vec<u8> = (0..count)
            .map(|at| ((sent.len() + at) % 251) as u8)
            .collect();
        program.write_all(&bytes).unwrap();
        sent.extend(bytes);
    }

    #[test]
    fn a_process_that_goes_on_writing_does_not_keep_an_ended_program() {
        for reads in [false, true] {
            let (mut terminal, mut program) = terminal();
            let (mut sent, mut received) = (Vec::new(), Vec::<u8>::new());
            let mut buffer = [0; PIPE_CHUNK];
            // A running program can write any amount.
            for _ in 0..40 {
                write(&mut program, &mut sent, 4096);
                terminal.keep(UNREAD_LIMIT);
                let count = terminal.read(&mut buffer).unwrap();
                received.extend(&buffer[..count]);
            }
            assert!(terminal.line.is_some());

            let mut rounds = 0;
            while terminal.line.is_some() {
                rounds += 1;
                assert!(rounds <= UNREAD_LIMIT / 4096, "the terminal stays open");
                write(&mut program, &mut sent, 4096);
                terminal.keep_rest();
                if reads {
                    let count = terminal.read(&mut buffer).unwrap();
                    received.extend(&buffer[..count]);
                }
            }
            assert!(terminal.line().is_err());
            // What was there is still read, in order, and then the end.
            while let Ok(count @ 1..) = terminal.read(&mut buffer) {
                received.extend(&buffer[..count]);
            }
            assert_eq!(terminal.read(&mut buffer).unwrap(), 0);
            assert!(received == sent, "{} of {}", received.len(), sent.len());
        }
    }
}
