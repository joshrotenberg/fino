//! Lets a thread that sleeps in an event loop notice an interrupt request.
//!
//! [`InterruptHandle::request`](super::InterruptHandle::request) can run in a
//! signal handler or on another thread. Writing to a descriptor the sleeping
//! loop watches is the one thing a signal handler may do to wake it.

#[cfg(unix)]
mod descriptor {
    use std::{
        io::{self, Read},
        os::{
            fd::{AsFd, OwnedFd},
            unix::net::UnixStream,
        },
        sync::OnceLock,
    };

    /// A connected pair: `signal` writes to one end and loops watch the other.
    /// The pair is made when the first loop asks, and lives as long as the
    /// handle, so `signal` never writes to a descriptor that was reused.
    #[derive(Default)]
    pub(crate) struct LoopWake(OnceLock<Option<(UnixStream, UnixStream)>>);

    impl LoopWake {
        /// Make the watched end readable. This is async-signal-safe: it reads
        /// one atomic and makes one `write` call, and takes no lock.
        pub(crate) fn signal(&self) {
            if let Some(Some((_, sender))) = self.0.get() {
                // A full buffer already holds a wake-up.
                let _ = rustix::io::write(sender, &[1]);
            }
        }

        /// A descriptor that becomes readable after each `signal`. Every
        /// caller gets its own duplicate to register with its poller, and
        /// calls `drain` when the poller reports it.
        pub(crate) fn descriptor(&self) -> io::Result<OwnedFd> {
            let pair = self.0.get_or_init(|| {
                let (receiver, sender) = UnixStream::pair().ok()?;
                receiver.set_nonblocking(true).ok()?;
                sender.set_nonblocking(true).ok()?;
                Some((receiver, sender))
            });
            match pair {
                Some((receiver, _)) => receiver.as_fd().try_clone_to_owned(),
                None => Err(io::Error::other("no descriptor for interrupt wake-ups")),
            }
        }

        /// Discard the wake-ups received so far.
        pub(crate) fn drain(&self) {
            if let Some(Some((receiver, _))) = self.0.get() {
                let mut buffer = [0; 64];
                let mut receiver: &UnixStream = receiver;
                while matches!(receiver.read(&mut buffer), Ok(count) if count == buffer.len()) {}
            }
        }
    }
}

#[cfg(unix)]
pub(crate) use descriptor::LoopWake;

/// Without a descriptor to watch, a sleeping loop looks at the handle on a
/// timer instead.
#[cfg(not(unix))]
#[derive(Default)]
pub(crate) struct LoopWake;

#[cfg(not(unix))]
impl LoopWake {
    pub(crate) fn signal(&self) {}
}
