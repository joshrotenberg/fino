//! A bounded, thread-safe route for application events and logs.
use std::io::{self, Write};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

pub const OUTPUT_CAPACITY: usize = 128;
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;

struct Binding {
    id: u64,
    sender: mpsc::SyncSender<String>,
}
#[derive(Default)]
struct State {
    next: u64,
    binding: Option<Binding>,
}

#[derive(Clone, Default)]
pub struct Output(Arc<Mutex<State>>);

impl Output {
    /// Enqueue one complete line without waiting for terminal I/O. Success means
    /// queued, not delivered. Full queues return WouldBlock; detached sinks return
    /// NotConnected. The producer decides whether to drop, retry, or stop.
    pub fn emit(&self, message: impl Into<String>) -> io::Result<()> {
        let mut message = message.into();
        if message.len() > MAX_MESSAGE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "output message exceeds 64 KiB",
            ));
        }
        if !message.ends_with('\n') {
            message.push('\n');
        }
        let state = self
            .0
            .lock()
            .map_err(|_| io::Error::other("output lock poisoned"))?;
        let binding = state.binding.as_ref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "no output sink attached")
        })?;
        binding
            .sender
            .try_send(message)
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => {
                    io::Error::new(io::ErrorKind::WouldBlock, "output queue full")
                }
                mpsc::TrySendError::Disconnected(_) => {
                    io::Error::new(io::ErrorKind::BrokenPipe, "output sink stopped")
                }
            })
    }

    /// Attach one writer. A writer must eventually return. Closing the connection
    /// stops admission, drains queued messages, and joins its worker.
    pub fn attach<F>(&self, mut writer: F) -> io::Result<OutputConnection>
    where
        F: FnMut(String) -> io::Result<()> + Send + 'static,
    {
        let mut state = self
            .0
            .lock()
            .map_err(|_| io::Error::other("output lock poisoned"))?;
        if state.binding.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "output sink already attached",
            ));
        }
        let (sender, receiver) = mpsc::sync_channel(OUTPUT_CAPACITY);
        let worker = thread::Builder::new()
            .name("repl-output".into())
            .spawn(move || {
                for message in receiver {
                    writer(message)?;
                }
                Ok(())
            })?;
        state.next += 1;
        let id = state.next;
        state.binding = Some(Binding { id, sender });
        Ok(OutputConnection {
            output: self.clone(),
            id,
            worker: Some(worker),
        })
    }

    pub fn attach_stdout(&self) -> io::Result<OutputConnection> {
        self.attach(write_stdout)
    }
}

pub(crate) fn write_stdout(message: String) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(message.as_bytes())?;
    stdout.flush()
}

pub struct OutputConnection {
    output: Output,
    id: u64,
    worker: Option<JoinHandle<io::Result<()>>>,
}

impl OutputConnection {
    fn stop(&mut self) -> io::Result<()> {
        // Disconnect before joining, without retaining the mutex across I/O.
        let mut state = self
            .output
            .0
            .lock()
            .map_err(|_| io::Error::other("output lock poisoned"))?;
        if state.binding.as_ref().is_some_and(|b| b.id == self.id) {
            state.binding = None;
        }
        drop(state);
        match self.worker.take() {
            Some(worker) => worker
                .join()
                .map_err(|_| io::Error::other("output worker panicked"))?,
            None => Ok(()),
        }
    }

    pub fn close(mut self) -> io::Result<()> {
        self.stop()
    }
}

impl Drop for OutputConnection {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
