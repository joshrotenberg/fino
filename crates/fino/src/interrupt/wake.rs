//! Lets a thread that sleeps in an event loop notice an interrupt request.
//!
//! [`InterruptHandle::request`](super::InterruptHandle::request) can run in a
//! signal handler or on another thread. Writing to a descriptor the sleeping
//! loop watches is the one thing a signal handler may do to wake it.

#[cfg(all(unix, feature = "host"))]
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
    /// handle, so `signal` never writes to a descriptor that was closed or
    /// reused. Both ends and every duplicate close on `exec`, so a child
    /// process cannot hold or fill the pair.
    #[derive(Default)]
    pub(crate) struct LoopWake(OnceLock<Option<(UnixStream, UnixStream)>>);

    impl LoopWake {
        /// Make the watched end readable. This is async-signal-safe: it reads
        /// one atomic and makes one `write` call that cannot block, takes no
        /// lock, and restores `errno` for the code the signal interrupted.
        pub(crate) fn signal(&self) {
            if let Some(Some((_, sender))) = self.0.get() {
                let interrupted = errno::errno();
                // A full buffer already holds a wake-up.
                let _ = rustix::io::write(sender, &[1]);
                errno::set_errno(interrupted);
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

    #[cfg(test)]
    mod tests {
        use std::{
            io::Read,
            os::{fd::AsFd, unix::net::UnixStream},
        };

        use rustix::io::{FdFlags, fcntl_getfd};

        use super::LoopWake;

        #[test]
        fn a_signal_before_any_loop_asked_writes_nothing() {
            let wake = LoopWake::default();
            wake.signal();
            let watched = UnixStream::from(wake.descriptor().unwrap());
            let mut byte = [0];
            let error = (&watched).read(&mut byte).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
        }

        #[test]
        fn a_signal_is_readable_until_drained_and_a_full_buffer_keeps_errno() {
            let wake = LoopWake::default();
            let watched = UnixStream::from(wake.descriptor().unwrap());
            // Far more wake-ups than the socket holds: the surplus is refused
            // without blocking, and the refusals are invisible to the caller.
            errno::set_errno(errno::Errno(4242));
            for _ in 0..100_000 {
                wake.signal();
            }
            assert_eq!(errno::errno().0, 4242);
            let mut byte = [0];
            assert_eq!((&watched).read(&mut byte).unwrap(), 1);
            wake.drain();
            let error = (&watched).read(&mut byte).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
            wake.signal();
            assert_eq!((&watched).read(&mut byte).unwrap(), 1);
        }

        #[test]
        fn every_descriptor_closes_on_exec() {
            let wake = LoopWake::default();
            let watched = wake.descriptor().unwrap();
            let Some(Some((receiver, sender))) = wake.0.get() else {
                panic!("the pair was not made");
            };
            for descriptor in [watched.as_fd(), receiver.as_fd(), sender.as_fd()] {
                assert!(fcntl_getfd(descriptor).unwrap().contains(FdFlags::CLOEXEC));
            }
        }
    }
}

#[cfg(all(unix, feature = "host"))]
pub(crate) use descriptor::LoopWake;

/// Without a descriptor to watch, a sleeping loop looks at the handle on a
/// timer instead.
#[cfg(not(all(unix, feature = "host")))]
#[derive(Default)]
pub(crate) struct LoopWake;

#[cfg(not(all(unix, feature = "host")))]
impl LoopWake {
    pub(crate) fn signal(&self) {}
}
