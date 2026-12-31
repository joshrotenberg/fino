//! What a thread has cost the machine, for tests that show a wait costs
//! nothing. Only Linux says. Elsewhere everything here reads zero.

/// The CPU clock of one thread, which others can read while it lives.
#[derive(Clone, Copy)]
pub struct ThreadClock {
    #[cfg(target_os = "linux")]
    id: libc::clockid_t,
}

#[cfg(target_os = "linux")]
impl ThreadClock {
    /// The clock of the calling thread.
    pub fn current() -> Self {
        let mut id = 0;
        // SAFETY: the calling thread is alive, and the call writes one clock
        // id, to the one it is given.
        let result = unsafe { libc::pthread_getcpuclockid(libc::pthread_self(), &mut id) };
        assert_eq!(result, 0);
        Self { id }
    }

    /// Seconds of CPU the thread has used.
    pub fn seconds(self) -> f64 {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: the call writes one `timespec`, to the one it is given. It
        // fails for a thread that has ended.
        let result = unsafe { libc::clock_gettime(self.id, &mut time) };
        assert_eq!(result, 0);
        time.tv_sec as f64 + time.tv_nsec as f64 / 1e9
    }
}

#[cfg(not(target_os = "linux"))]
impl ThreadClock {
    pub fn current() -> Self {
        Self {}
    }

    pub fn seconds(self) -> f64 {
        0.0
    }
}

/// How often the calling thread has gone to sleep.
#[allow(
    dead_code,
    reason = "one of the tests that share this file reads only the CPU"
)]
pub fn thread_sleeps() -> u64 {
    std::fs::read_to_string("/proc/thread-self/status")
        .unwrap_or_default()
        .lines()
        .find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"))
        .and_then(|count| count.trim().parse().ok())
        .unwrap_or(0)
}
