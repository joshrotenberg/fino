//! Stops the children that Fino leaves behind, SIGKILL included.
//!
//! A killed Fino runs no code, so a second process acts for it: the guard,
//! which starts with the first child. It waits for the end of a pipe whose
//! other end only Fino holds, plus each child between its fork and its exec.
//! When the pipe closes, the guard kills every process group that is still in
//! a table of shared memory.
//!
//! A child's group enters the table before the child's program runs, and
//! leaves it before Fino reaps the child. An ID in the table therefore names
//! Fino's own group for as long as Fino runs. Registering costs no system call.
//!
//! The `fino` program starts itself again as the guard, so the guard holds
//! none of the script's memory. A Rust host is some other program. There the
//! guard is a fork of the host, which keeps the memory the host had then.
use std::{
    env,
    ffi::OsStr,
    io,
    os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd},
    path::PathBuf,
    process::Command,
    ptr,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicI32, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use libc::c_int;
use rustix::{
    mm::{MapFlags, ProtFlags, mmap, mmap_anonymous},
    process::{Pid, Signal, WaitOptions, kill_process, waitpid},
};

use super::launch::{SignalsBlocked, default_signals, spawn_guard, unblock_signals};

/// How many children one Fino can have at a time.
const ENTRIES: usize = 65_536;
const FREE: i32 = 0;
pub(super) const RESERVED: i32 = -1;

/// The guard gives killed groups about a second to go away.
const KILL_ROUNDS: u32 = 500;
const KILL_PAUSE_US: u32 = 2_000;
const GRACE_PAUSE_US: u32 = 20_000;

/// The guard's `argv[0]`. It leaves "fino" out, so that `pkill fino` and
/// `pkill -f script.luau` do not kill the guard along with Fino.
const NAME: &std::ffi::CStr = c"child-guard";

/// The guard's only argument. Change it with the table's layout, since a `fino`
/// file that is replaced while it runs can start another version as the guard.
const LAYOUT: &str = "2";

/// More descriptors than this are not worth closing one by one.
const CLOSED_ONE_BY_ONE: c_int = 65_536;

type Table = [Slot; ENTRIES];

#[derive(Default)]
#[repr(C)]
struct Slot {
    group: AtomicI32,
    /// How long the group has between SIGTERM and SIGKILL. Zero skips SIGTERM.
    grace_ms: AtomicU32,
    /// Not zero once Fino has sent SIGTERM. `grace_ms` is then what is left.
    asked: AtomicU32,
}

struct Guard {
    process: Pid,
    // The guard reads the end of this pipe when Fino is gone.
    _alive: io::PipeWriter,
}

struct Registry {
    /// A host that forks must not share its parent's table.
    owner: u32,
    table: &'static Table,
    /// The table as a file, for a guard that starts from a program.
    file: Option<OwnedFd>,
    guard: Guard,
    /// Every entry from here on has always been free.
    used: usize,
}

static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);

/// The program that becomes the guard when its `argv[0]` is [`NAME`].
static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

/// Become the guard if this process was started as one. Otherwise note that
/// this program can. Call it before anything else in `main`.
pub fn enter() {
    let mut args = env::args_os();
    if args.next().is_some_and(|name| name == guard_name()) {
        if args.next().is_none_or(|layout| layout != LAYOUT) {
            std::process::exit(1);
        }
        // SAFETY: `Guard::start` passes the table as stdout.
        let Ok(table) = map_table(Some(unsafe { BorrowedFd::borrow_raw(1) })) else {
            std::process::exit(1);
        };
        // SAFETY: nothing else runs in this process.
        unsafe { watch(0, table) };
    }
    // The link still names the running program after its file is replaced.
    let program = if cfg!(target_os = "linux") {
        Some(PathBuf::from("/proc/self/exe"))
    } else {
        env::current_exe().ok()
    };
    if let Some(program) = program {
        let _ = PROGRAM.set(program);
    }
}

/// Whether this is the `fino` program, which changes its environment only before
/// it runs a script, and not some other Rust host.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(super) fn is_program() -> bool {
    PROGRAM.get().is_some()
}

/// End the guard before an orderly exit, so that it does not become an orphan.
pub fn finish() {
    let Some(registry) = REGISTRY.lock().unwrap().take() else {
        return;
    };
    let idle = |slot: &Slot| slot.group.load(Ordering::SeqCst) == FREE;
    if registry.owner == std::process::id() && registry.table[..registry.used].iter().all(idle) {
        let guard = registry.guard.process;
        let _ = kill_process(guard, Signal::KILL);
        let _ = waitpid(Some(guard), WaitOptions::empty());
    }
}

fn guard_name() -> &'static OsStr {
    use std::os::unix::ffi::OsStrExt;
    OsStr::from_bytes(NAME.to_bytes())
}

/// A place in the table for one child. Dropping it takes the child out.
pub(super) struct Entry(&'static Slot);

impl Entry {
    /// Reserve a place, and start the guard if it is not running.
    pub(super) fn reserve(grace: Duration) -> io::Result<Self> {
        let mut registry = REGISTRY.lock().unwrap();
        let registry = match &mut *registry {
            Some(current) if current.owner == std::process::id() => {
                if !current.guard.is_running() {
                    // Something killed the guard, or the program could not
                    // become one, as when the dynamic loader started it.
                    // A fork works in both cases.
                    current.file = None;
                    current.guard = Guard::start(current.table, current.file.as_ref())?;
                }
                current
            }
            stale => {
                let file = PROGRAM.get().and_then(|_| table_file().ok());
                let table = map_table(file.as_ref().map(AsFd::as_fd))?;
                stale.insert(Registry {
                    owner: std::process::id(),
                    table,
                    guard: Guard::start(table, file.as_ref())?,
                    file,
                    used: 0,
                })
            }
        };
        let free = |slot: &&Slot| slot.group.load(Ordering::Relaxed) == FREE;
        let (index, entry) = registry
            .table
            .iter()
            .enumerate()
            .find(|(_, entry)| free(entry))
            .ok_or_else(|| io::Error::other(format!("more than {ENTRIES} live children")))?;
        entry.grace_ms.store(milliseconds(grace), Ordering::Relaxed);
        entry.asked.store(0, Ordering::Relaxed);
        entry.group.store(RESERVED, Ordering::SeqCst);
        registry.used = registry.used.max(index + 1);
        Ok(Self(entry))
    }

    /// The child stores its own ID here before exec, or the kernel does.
    pub(super) fn group(&self) -> &'static AtomicI32 {
        &self.0.group
    }

    /// Fino has sent SIGTERM. If it is killed now, the guard waits for the
    /// rest of the grace period and does not ask again.
    pub(super) fn asked(&self, left: Duration) {
        self.0.grace_ms.store(milliseconds(left), Ordering::Relaxed);
        self.0.asked.store(1, Ordering::SeqCst);
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.0.group.store(FREE, Ordering::SeqCst);
    }
}

fn milliseconds(duration: Duration) -> u32 {
    u32::try_from(duration.as_nanos().div_ceil(1_000_000)).unwrap_or(u32::MAX)
}

/// Shared memory that a program can be started with.
fn table_file() -> io::Result<OwnedFd> {
    #[cfg(target_os = "linux")]
    let file = rustix::fs::memfd_create(NAME, rustix::fs::MemfdFlags::CLOEXEC)?;
    #[cfg(not(target_os = "linux"))]
    let file = {
        use rustix::{fs::Mode, shm};

        let name = format!("/{}-{}", guard_name().display(), std::process::id());
        // A process that had this ID may have been killed before the unlink.
        let _ = shm::unlink(&name);
        let flags = shm::OFlags::RDWR | shm::OFlags::CREATE | shm::OFlags::EXCL;
        let file = shm::open(&name, flags, Mode::RUSR | Mode::WUSR)?;
        shm::unlink(&name)?;
        file
    };
    rustix::fs::ftruncate(&file, size_of::<Table>() as u64)?;
    Ok(file)
}

/// Map the table, which starts out zeroed. That is a table of free entries.
fn map_table(file: Option<BorrowedFd<'_>>) -> io::Result<&'static Table> {
    let (length, access) = (size_of::<Table>(), ProtFlags::READ | ProtFlags::WRITE);
    // SAFETY: a new mapping aliases nothing in this process, and it is never
    // unmapped. Other processes only use atomic operations on it.
    unsafe {
        let table = match file {
            Some(file) => mmap(ptr::null_mut(), length, access, MapFlags::SHARED, file, 0)?,
            None => mmap_anonymous(ptr::null_mut(), length, access, MapFlags::SHARED)?,
        };
        Ok(&*table.cast::<Table>())
    }
}

impl Guard {
    fn start(table: &'static Table, file: Option<&OwnedFd>) -> io::Result<Self> {
        let (ended, alive) = io::pipe()?;
        let program = match (PROGRAM.get(), file) {
            (Some(program), Some(file)) => {
                let ended = ended.try_clone()?.into();
                spawn_guard(
                    Command::new(program).arg(LAYOUT),
                    guard_name(),
                    ended,
                    file.try_clone()?,
                )
                .ok()
            }
            _ => None,
        };
        let process = match program {
            Some(process) => process,
            None => Self::fork(&ended, table)?,
        };
        Ok(Self {
            process,
            _alive: alive,
        })
    }

    fn fork(ended: &io::PipeReader, table: &'static Table) -> io::Result<Pid> {
        let masked = SignalsBlocked::new();
        // SAFETY: the forked process only runs `watch`, which makes system
        // calls and touches no lock and no allocator.
        let process = match unsafe { libc::fork() } {
            -1 => return Err(io::Error::last_os_error()),
            0 => unsafe { watch(ended.as_raw_fd(), table) },
            process => Pid::from_raw(process).expect("forked process ID"),
        };
        drop(masked);
        Ok(process)
    }

    fn is_running(&self) -> bool {
        matches!(waitpid(Some(self.process), WaitOptions::NOHANG), Ok(None))
    }
}

/// The guard process.
///
/// # Safety
///
/// Call it only in a process that just started or was just forked with every
/// signal blocked. It closes every descriptor but `ended`.
unsafe fn watch(ended: RawFd, table: &Table) -> ! {
    // SAFETY: async-signal-safe calls on this process alone.
    unsafe {
        default_signals();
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
        #[cfg(target_os = "linux")]
        libc::prctl(libc::PR_SET_NAME, NAME.as_ptr());
        // Hold none of Fino's descriptors open, its standard streams included.
        libc::dup2(ended, 0);
        close_from(1);
        unblock_signals();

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
    let free = |slot: &Slot| slot.group.load(Ordering::SeqCst) == FREE;
    let used = table.iter().rposition(|slot| !free(slot));
    let table = &table[..used.map_or(0, |last| last + 1)];
    let started = Instant::now();
    let mut killed_for = 0;
    let mut first = true;
    while killed_for < KILL_ROUNDS {
        let elapsed = started.elapsed().as_millis();
        let (mut remain, mut waiting, mut killing) = (false, false, false);
        for slot in table {
            let group = slot.group.load(Ordering::SeqCst);
            if group <= 0 {
                continue;
            }
            let in_grace = elapsed < slot.grace_ms.load(Ordering::Relaxed).into();
            let ask = first && slot.asked.load(Ordering::SeqCst) == 0;
            let signal = match (in_grace, ask) {
                // Repeat this until the group is gone. On macOS a process that
                // is being forked can miss a signal sent to its group (#305),
                // and EPERM means that only zombies are left.
                (false, _) => libc::SIGKILL,
                (true, true) => libc::SIGTERM,
                (true, false) => 0,
            };
            // SAFETY: only sends signals.
            if unsafe { libc::kill(-group, signal) } == 0 {
                remain = true;
                waiting |= in_grace;
                killing |= !in_grace;
                if signal == libc::SIGTERM {
                    // A stopped process handles SIGTERM once it goes on.
                    unsafe { libc::kill(-group, libc::SIGCONT) };
                }
            } else {
                slot.group.store(FREE, Ordering::SeqCst);
            }
        }
        if !remain {
            return;
        }
        first = false;
        killed_for += u32::from(!waiting);
        // SAFETY: only sleeps.
        unsafe {
            libc::usleep(if killing {
                KILL_PAUSE_US
            } else {
                GRACE_PAUSE_US
            })
        };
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
        for descriptor in first..libc::getdtablesize().min(CLOSED_ONE_BY_ONE) {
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
        let first = Entry::reserve(Duration::ZERO)?;
        first.group().store(i32::MAX, Ordering::SeqCst);
        let killed = guard();
        kill_process(killed, Signal::KILL)?;
        // Another test's child may notice the end of the guard first.
        while guard() == killed {
            drop(Entry::reserve(Duration::ZERO)?);
        }
        let second = Entry::reserve(Duration::ZERO)?;
        assert_eq!(first.group().load(Ordering::SeqCst), i32::MAX);
        assert!(!std::ptr::eq(first.group(), second.group()));
        first.group().store(RESERVED, Ordering::SeqCst);
        Ok(())
    }
}
