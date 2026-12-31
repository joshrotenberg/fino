use std::{
    io::{self, BufRead, Cursor, Read},
    sync::{Arc, Mutex},
};

#[cfg(unix)]
use std::io::{BufReader, IsTerminal};

use fino::{
    InterruptHandle,
    mlua::{self, Lua, MultiValue, Table, Value},
};

/// The script and the piped REPL consume the same buffered stream. Interactive
/// terminal reads leave later keystrokes in the terminal for the line editor.
#[derive(Clone)]
pub(super) struct Input {
    interrupt: InterruptHandle,
    source: Arc<Mutex<Source>>,
}

struct Source {
    #[cfg(unix)]
    reader: BufReader<unix::Stdin>,
    // Input that an earlier call took and could not return, because its
    // deadline had passed. It comes before what `reader` holds.
    kept: Cursor<Vec<u8>>,
}

/// How much input a call waits for.
#[derive(Clone, Copy)]
enum Want {
    /// What has arrived, up to this many bytes.
    Piece(usize),
    /// Everything up to a line feed, which is included.
    Line,
    /// Everything up to the end, or one byte more than this.
    All(u64),
}

impl Want {
    fn is_met(self, bytes: &[u8]) -> bool {
        match self {
            Self::Piece(_) => !bytes.is_empty(),
            Self::Line => bytes.last() == Some(&b'\n'),
            Self::All(limit) => bytes.len() as u64 > limit,
        }
    }

    /// Append input to `bytes`. After an error, `bytes` has what was taken before it.
    fn take(self, mut from: &mut dyn BufRead, bytes: &mut Vec<u8>) -> io::Result<()> {
        match self {
            Self::Piece(size) => {
                let start = bytes.len();
                bytes.resize(start + size, 0);
                let count = from.read(&mut bytes[start..]);
                bytes.truncate(start + *count.as_ref().unwrap_or(&0));
                count?;
            }
            Self::Line => {
                from.read_until(b'\n', bytes)?;
            }
            Self::All(limit) => {
                let rest = limit.saturating_add(1) - bytes.len() as u64;
                Read::take(&mut from, rest).read_to_end(bytes)?;
            }
        }
        Ok(())
    }
}

impl Input {
    pub(super) fn new(interrupt: InterruptHandle) -> Self {
        let source = Source {
            #[cfg(unix)]
            reader: {
                let terminal = io::stdin().is_terminal();
                let reader = unix::Stdin::new(terminal, interrupt.clone());
                let capacity = if terminal { 1 } else { 8192 };
                BufReader::with_capacity(capacity, reader)
            },
            kept: Cursor::default(),
        };
        Self {
            interrupt,
            source: Arc::new(Mutex::new(source)),
        }
    }

    pub(super) fn install(&self, lua: &Lua, io: &Table) -> mlua::Result<()> {
        let input = self.clone();
        io.raw_set(
            "read",
            // `io.read_all` also passes its limit. It then gets all the input in
            // one call, and `true`. A `read` that replaces this one can ignore
            // the limit and return parts.
            lua.create_function(move |lua, (size, all): (Value, Option<f64>)| {
                let size = match size {
                    Value::Integer(size) if (1..=16_384).contains(&size) => size as usize,
                    _ => {
                        return Err(mlua::Error::runtime(
                            "stdin read size must be an integer between 1 and 16384",
                        ));
                    }
                };
                let want = all.map_or(Want::Piece(size), |limit| Want::All(limit as u64));
                let bytes = input.read(true, want)?;
                let bytes = if bytes.is_empty() {
                    Value::Nil
                } else {
                    Value::String(lua.create_string(bytes)?)
                };
                let mut values = vec![bytes];
                values.extend(all.map(|_| Value::Boolean(true)));
                Ok(MultiValue::from_vec(values))
            })?,
        )?;
        let input = self.clone();
        io.raw_set(
            "read_line",
            lua.create_function(move |lua, ()| {
                let mut line = input.read(true, Want::Line)?;
                if line.is_empty() {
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
        let read = self.read(false, Want::Line)?;
        line.extend_from_slice(&read);
        Ok(read.len())
    }

    /// Return the input that `want` asks for, or less at the end of the input.
    /// A deadline that passes first keeps what was taken for the next call. An
    /// interrupt drops it: the user gave up the line, and the REPL must not run
    /// the rest of it.
    fn read(&self, script_input: bool, want: Want) -> mlua::Result<Vec<u8>> {
        self.interrupt.check()?;
        let source = &mut *self.source.lock().unwrap();
        let mut bytes = Vec::new();
        let mut result = want.take(&mut source.kept, &mut bytes);
        if result.is_ok() && !want.is_met(&bytes) {
            #[cfg(unix)]
            {
                source.reader.get_mut().script_input = script_input;
                result = want.take(&mut source.reader, &mut bytes);
            }
            #[cfg(not(unix))]
            {
                let _ = script_input;
                result = want.take(&mut io::stdin().lock(), &mut bytes);
            }
        }
        let result = self
            .interrupt
            .check()
            .and_then(|()| result.map_err(|error| mlua::Error::runtime(format!("stdin: {error}"))));
        if result.is_err() && !self.interrupt.is_requested() {
            let used = source.kept.position() as usize;
            bytes.extend_from_slice(&source.kept.get_ref()[used..]);
            source.kept = Cursor::new(bytes);
            return result.map(|()| Vec::new());
        }
        result?;
        if source.kept.position() == source.kept.get_ref().len() as u64 {
            source.kept = Cursor::default();
        }
        if !bytes.is_empty() {
            InterruptHandle::hand_over();
        }
        Ok(bytes)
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
