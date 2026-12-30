//! Stops the children that Fino leaves behind, SIGKILL included.
//!
//! A killed Fino runs no code, so a second process acts for it: the guard, a
//! fork that starts with the first child. It waits for the end of a pipe whose
//! other end only Fino holds, plus each child between its fork and its exec.
//! When the pipe closes, the guard kills every process group that is still in
//! a table of shared memory.
//!
//! A child's group enters the table before the child's program runs, and
//! leaves it before Fino reaps the child. An ID in the table therefore names
//! Fino's own group for as long as Fino runs. Registering costs no system call.
use std::{
    io,
    os::fd::{AsRawFd, RawFd},
    sync::{
        Mutex,
        atomic::{AtomicI32, Ordering},
    },
};

use libc::c_int;
use rustix::{
    mm::{MapFlags, ProtFlags, mmap_anonymous},
    process::{Pid, WaitOptions, waitpid},
};

/// How many children one Fino can have at a time.
const ENTRIES: usize = 65_536;
const FREE: i32 = 0;
pub(super) const RESERVED: i32 = -1;

/// The guard gives killed groups about a second to go away.
const KILL_ROUNDS: u32 = 500;
const KILL_PAUSE_US: u32 = 2_000;

type Table = [AtomicI32; ENTRIES];

struct Guard {
    process: Pid,
    // The guard reads the end of this pipe when Fino is gone.
    _alive: io::PipeWriter,
}

struct Registry {
    /// A host that forks must not share its parent's table.
    owner: u32,
    table: &'static Table,
    guard: Guard,
    next: usize,
}

static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);

/// A place in the table for one child. Dropping it takes the child out.
pub(super) struct Entry(&'static AtomicI32);

impl Entry {
    /// Reserve a place, and start the guard if it is not running.
    pub(super) fn reserve() -> io::Result<Self> {
        let mut registry = REGISTRY.lock().unwrap();
        let registry = match &mut *registry {
            Some(current) if current.owner == std::process::id() => {
                if !current.guard.is_running() {
                    current.guard = Guard::start(current.table)?;
                }
                current
            }
            stale => {
                let table = shared_table()?;
                stale.insert(Registry {
                    owner: std::process::id(),
                    table,
                    guard: Guard::start(table)?,
                    next: 0,
                })
            }
        };
        for _ in 0..ENTRIES {
            let entry = &registry.table[registry.next];
            registry.next = (registry.next + 1) % ENTRIES;
            if entry.load(Ordering::Relaxed) == FREE {
                entry.store(RESERVED, Ordering::Relaxed);
                return Ok(Self(entry));
            }
        }
        Err(io::Error::other(format!(
            "more than {ENTRIES} live children"
        )))
    }

    /// The child stores its own ID here before exec, or the kernel does.
    pub(super) fn group(&self) -> &'static AtomicI32 {
        self.0
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.0.store(FREE, Ordering::SeqCst);
    }
}

fn shared_table() -> io::Result<&'static Table> {
    // SAFETY: a new anonymous mapping aliases nothing. It is zeroed, which is
    // a valid table of free entries, and it is never unmapped.
    unsafe {
        let table = mmap_anonymous(
            std::ptr::null_mut(),
            size_of::<Table>(),
            ProtFlags::READ | ProtFlags::WRITE,
            MapFlags::SHARED,
        )?;
        Ok(&*table.cast::<Table>())
    }
}

impl Guard {
    fn start(table: &'static Table) -> io::Result<Self> {
        let (ended, alive) = io::pipe()?;
        let masked = super::launch::SignalsBlocked::new();
        // SAFETY: the forked process only runs `watch`, which makes system
        // calls and touches no lock and no allocator.
        let process = match unsafe { libc::fork() } {
            -1 => return Err(io::Error::last_os_error()),
            0 => unsafe { watch(ended.as_raw_fd(), table) },
            process => Pid::from_raw(process).expect("forked process ID"),
        };
        drop(masked);
        Ok(Self {
            process,
            _alive: alive,
        })
    }

    fn is_running(&self) -> bool {
        matches!(waitpid(Some(self.process), WaitOptions::NOHANG), Ok(None))
    }
}

/// The guard process. It starts with every signal blocked.
///
/// # Safety
///
/// Call it only in a process that was just forked.
unsafe fn watch(ended: RawFd, table: &Table) -> ! {
    // SAFETY: async-signal-safe calls on this process alone.
    unsafe {
        // A terminal or a supervisor may signal the guard along with Fino.
        for signal in [
            libc::SIGHUP,
            libc::SIGINT,
            libc::SIGQUIT,
            libc::SIGPIPE,
            libc::SIGALRM,
            libc::SIGTERM,
            libc::SIGUSR1,
            libc::SIGUSR2,
            libc::SIGTSTP,
            libc::SIGTTIN,
            libc::SIGTTOU,
        ] {
            libc::signal(signal, libc::SIG_IGN);
        }
        libc::setpgid(0, 0);
        libc::chdir(c"/".as_ptr());
        // A name without "fino", so that `pkill fino` leaves the guard alone.
        #[cfg(target_os = "linux")]
        libc::prctl(libc::PR_SET_NAME, c"child-guard".as_ptr());
        // Hold none of Fino's descriptors open, its standard streams included.
        libc::dup2(ended, 0);
        close_from(1);
        super::launch::unblock_signals();

        let mut byte = 0_u8;
        loop {
            match libc::read(0, (&raw mut byte).cast(), 1) {
                -1 if io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) => {}
                read if read > 0 => {}
                _ => break,
            }
        }
        kill_groups(table);
        libc::_exit(0)
    }
}

fn kill_groups(table: &Table) {
    for _ in 0..KILL_ROUNDS {
        let mut remain = false;
        for entry in table {
            let group = entry.load(Ordering::SeqCst);
            if group <= 0 {
                continue;
            }
            // Repeat until the group is gone. On macOS a process that is
            // being forked can miss a signal sent to its group (#305), and
            // EPERM means that only zombies are left.
            // SAFETY: only sends a signal.
            if unsafe { libc::kill(-group, libc::SIGKILL) } == 0 {
                remain = true;
            } else {
                entry.store(FREE, Ordering::SeqCst);
            }
        }
        if !remain {
            return;
        }
        // SAFETY: only sleeps.
        unsafe { libc::usleep(KILL_PAUSE_US) };
    }
}

/// # Safety
///
/// Nothing in this process may use the closed descriptors afterwards.
unsafe fn close_from(first: c_int) {
    // SAFETY: plain system calls, and the caller gives up the descriptors.
    unsafe {
        #[cfg(target_os = "linux")]
        if libc::syscall(libc::SYS_close_range, first, u32::MAX, 0) == 0 {
            return;
        }
        for descriptor in first..libc::getdtablesize() {
            libc::close(descriptor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::process::{Signal, kill_process};

    fn guard() -> Pid {
        REGISTRY.lock().unwrap().as_ref().unwrap().guard.process
    }

    #[test]
    fn a_guard_that_was_killed_is_replaced_and_keeps_the_table() -> io::Result<()> {
        let first = Entry::reserve()?;
        first.group().store(i32::MAX, Ordering::SeqCst);
        let killed = guard();
        kill_process(killed, Signal::KILL)?;
        // Another test's child may notice the end of the guard first.
        while guard() == killed {
            drop(Entry::reserve()?);
        }
        let second = Entry::reserve()?;
        assert_eq!(first.group().load(Ordering::SeqCst), i32::MAX);
        assert!(!std::ptr::eq(first.group(), second.group()));
        first.group().store(RESERVED, Ordering::SeqCst);
        Ok(())
    }
}
