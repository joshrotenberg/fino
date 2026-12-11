use std::io::{self, BufRead};

#[cfg(unix)]
use std::{
    io::{BufReader, IsTerminal},
    sync::{Arc, Mutex},
};

use fino::{
    InterruptHandle,
    mlua::{self, Lua, Table, Value},
};

/// The script and the piped REPL consume the same buffered stream. Interactive
/// terminal reads leave later keystrokes in the terminal for the line editor.
#[derive(Clone)]
pub(super) struct Input {
    interrupt: InterruptHandle,
    #[cfg(unix)]
    reader: Arc<Mutex<BufReader<unix::Stdin>>>,
}

impl Input {
    pub(super) fn new(interrupt: InterruptHandle) -> Self {
        Self {
            #[cfg(unix)]
            reader: {
                let terminal = io::stdin().is_terminal();
                let reader = unix::Stdin::new(terminal, interrupt.clone());
                let capacity = if terminal { 1 } else { 8192 };
                Arc::new(Mutex::new(BufReader::with_capacity(capacity, reader)))
            },
            interrupt,
        }
    }

    pub(super) fn install(&self, lua: &Lua, io: &Table) -> mlua::Result<()> {
        let input = self.clone();
        io.raw_set(
            "read",
            lua.create_function(move |lua, size: Value| {
                let size = match size {
                    Value::Integer(size) if (1..=16_384).contains(&size) => size as usize,
                    _ => {
                        return Err(mlua::Error::runtime(
                            "stdin read size must be an integer between 1 and 16384",
                        ));
                    }
                };
                let mut bytes = vec![0; size];
                let count = input.with_reader(true, |reader| reader.read(&mut bytes))?;
                if count == 0 {
                    Ok(None)
                } else {
                    lua.create_string(&bytes[..count]).map(Some)
                }
            })?,
        )?;
        let input = self.clone();
        io.raw_set(
            "read-line",
            lua.create_function(move |lua, ()| {
                let mut line = Vec::new();
                if input.with_reader(true, |reader| reader.read_until(b'\n', &mut line))? == 0 {
                    return Ok(None);
                }
                if line.last() == Some(&b'\n') {
                    line.pop();
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                }
                lua.create_string(line).map(Some)
            })?,
        )
    }

    /// Keep delimiters for the REPL reader and preserve byte strings for scripts.
    pub(super) fn read_until_newline(&self, line: &mut Vec<u8>) -> mlua::Result<usize> {
        self.with_reader(false, |reader| reader.read_until(b'\n', line))
    }

    fn with_reader<T>(
        &self,
        script_input: bool,
        read: impl FnOnce(&mut dyn BufRead) -> io::Result<T>,
    ) -> mlua::Result<T> {
        self.interrupt.check()?;
        #[cfg(unix)]
        let result = {
            let mut reader = self.reader.lock().unwrap();
            reader.get_mut().script_input = script_input;
            read(&mut *reader)
        };
        #[cfg(not(unix))]
        let result = {
            let _ = script_input;
            read(&mut io::stdin().lock())
        };
        self.interrupt.check()?;
        result.map_err(|error| mlua::Error::runtime(format!("stdin: {error}")))
    }
}

#[cfg(unix)]
mod unix {
    use fino::{DeadlineExceeded, InterruptHandle, Interrupted};
    use rustix::{
        event::{PollFd, PollFlags, Timespec, poll},
        fs::{Mode, OFlags, fstat, open},
        io::{Errno, read},
        termios::ttyname,
    };
    use std::{
        io::{self, Read},
        os::fd::{AsFd, OwnedFd},
        time::{Duration, Instant},
    };

    pub(super) struct Stdin {
        terminal: bool,
        pub(super) script_input: bool,
        tty: Option<OwnedFd>,
        interrupt: InterruptHandle,
    }

    impl Stdin {
        pub(super) fn new(terminal: bool, interrupt: InterruptHandle) -> Self {
            Self {
                terminal,
                script_input: false,
                tty: None,
                interrupt,
            }
        }
    }

    impl Read for Stdin {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let stdin = io::stdin();
            if self.terminal && self.script_input && self.tty.is_none() {
                // Open an independent nonblocking handle to this terminal. A
                // Ctrl-C can flush the line between poll and read. A duplicated
                // descriptor would share status flags with the shell.
                let name = ttyname(&stdin, Vec::new())?;
                let tty = open(
                    name.as_c_str(),
                    OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY,
                    Mode::empty(),
                )?;
                let original = fstat(&stdin)?;
                let opened = fstat(&tty)?;
                if (original.st_dev, original.st_ino, original.st_rdev)
                    != (opened.st_dev, opened.st_ino, opened.st_rdev)
                {
                    return Err(io::Error::other("could not reopen the stdin terminal"));
                }
                self.tty = Some(tty);
            }
            let fd = self.tty.as_ref().map_or_else(|| stdin.as_fd(), AsFd::as_fd);
            let mut fds = [PollFd::new(&fd, PollFlags::IN)];
            loop {
                if self.interrupt.is_requested() {
                    // BufRead retries Interrupted errors. Return Other so an
                    // aborted line unwinds and the caller can report cancellation.
                    return Err(io::Error::other(Interrupted));
                }
                let interval = Duration::from_millis(25);
                let wait = InterruptHandle::active_deadline().map_or(interval, |deadline| {
                    interval.min(deadline.saturating_duration_since(Instant::now()))
                });
                if wait.is_zero() {
                    return Err(io::Error::other(DeadlineExceeded));
                }
                let wait = Timespec::try_from(wait).expect("stdin poll interval fits Timespec");
                match poll(&mut fds, Some(&wait)) {
                    Ok(0) | Err(Errno::INTR) => continue,
                    Err(error) => return Err(error.into()),
                    Ok(_) if self.interrupt.is_requested() => continue,
                    Ok(_) => {}
                }
                match read(fd, &mut *buffer) {
                    Err(Errno::INTR | Errno::AGAIN) => continue,
                    result => return result.map_err(Into::into),
                }
            }
        }
    }
}
