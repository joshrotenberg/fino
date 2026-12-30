//! Starts a child in its own process group and tells the guard about it.
//!
//! `std::process::Command` can run code between fork and exec only by copying
//! the page tables of the whole process, which takes longer the more memory a
//! script uses. Here the child borrows Fino's memory until exec on Linux, and
//! the kernel starts it directly on macOS. A `Command` still describes the
//! program, its arguments, environment and working directory.
use std::{
    io,
    mem::MaybeUninit,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::process::ExitStatusExt,
    },
    process::{ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus},
};

use rustix::process::{Pid, WaitId, WaitIdOptions, WaitOptions, waitid, waitpid};

use super::guard::Entry;

pub(super) enum Stdio {
    Null,
    Inherit,
    Piped,
    File(OwnedFd),
}

/// How the child's process group starts.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Group {
    /// A new group in Fino's session.
    Own,
    /// A new session whose controlling terminal is the child's stdin.
    #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
    Session,
}

/// A direct child, which stays unreaped until a `wait` call.
pub(super) struct Child {
    process: Pid,
    // Taken before the child is reaped, since its ID can be reused after that.
    entry: Option<Entry>,
    status: Option<ExitStatus>,
    pub(super) stdin: Option<ChildStdin>,
    pub(super) stdout: Option<ChildStdout>,
    pub(super) stderr: Option<ChildStderr>,
}

impl Child {
    pub(super) fn id(&self) -> u32 {
        self.process.as_raw_nonzero().get().unsigned_abs()
    }

    pub(super) fn process(&self) -> Pid {
        self.process
    }

    /// Whether the child has ended. This does not reap it, so its process
    /// group ID still belongs to it.
    pub(super) fn has_exited(&self) -> io::Result<bool> {
        if self.status.is_some() {
            return Ok(true);
        }
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        Ok(waitid(WaitId::Pid(self.process), options)?.is_some())
    }

    /// Reap the child if it has ended.
    pub(super) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.status.is_none() && self.has_exited()? {
            return self.wait().map(Some);
        }
        Ok(self.status)
    }

    /// Wait for the child to end and reap it.
    pub(super) fn wait(&mut self) -> io::Result<ExitStatus> {
        if let Some(status) = self.status {
            return Ok(status);
        }
        let ended = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        rustix::io::retry_on_intr(|| waitid(WaitId::Pid(self.process), ended))?;
        self.entry.take();
        let (_, status) =
            rustix::io::retry_on_intr(|| waitpid(Some(self.process), WaitOptions::empty()))?
                .ok_or(io::ErrorKind::WouldBlock)?;
        let status = ExitStatus::from_raw(status.as_raw() as _);
        self.status = Some(status);
        Ok(status)
    }
}

/// Start `command` with the given stdin, stdout and stderr. The guard knows
/// its process group before the program runs.
pub(super) fn spawn(command: &Command, stdio: [Stdio; 3], group: Group) -> io::Result<Child> {
    let entry = Entry::reserve()?;
    let mut parent = [const { None::<OwnedFd> }; 3];
    let mut child = [const { None::<OwnedFd> }; 3];
    for (index, stdio) in stdio.into_iter().enumerate() {
        child[index] = match stdio {
            Stdio::Inherit => None,
            Stdio::File(file) => Some(above_stdio(file)?),
            Stdio::Null => {
                let null = std::fs::File::options()
                    .read(true)
                    .write(true)
                    .open("/dev/null")?;
                Some(above_stdio(null.into())?)
            }
            Stdio::Piped => {
                let (reader, writer) = io::pipe()?;
                let (reader, writer) = (reader.into(), writer.into());
                let (ours, theirs) = if index == 0 {
                    (writer, reader)
                } else {
                    (reader, writer)
                };
                parent[index] = Some(ours);
                Some(above_stdio(theirs)?)
            }
        };
    }
    let process = start(command, &child, group, &entry)?;
    let [stdin, stdout, stderr] = parent;
    Ok(Child {
        process,
        entry: Some(entry),
        status: None,
        stdin: stdin.map(Into::into),
        stdout: stdout.map(Into::into),
        stderr: stderr.map(Into::into),
    })
}

/// Keep a child's descriptor clear of 0 to 2, which are replaced one by one.
fn above_stdio(file: OwnedFd) -> io::Result<OwnedFd> {
    if file.as_raw_fd() > 2 {
        return Ok(file);
    }
    Ok(rustix::io::fcntl_dupfd_cloexec(&file, 3)?)
}

/// Blocks this thread's signals, so that no handler of the host runs in a
/// child that still shares or copies its memory.
pub(super) struct SignalsBlocked(libc::sigset_t);

impl SignalsBlocked {
    pub(super) fn new() -> Self {
        let mut all = MaybeUninit::uninit();
        let mut previous = MaybeUninit::uninit();
        // SAFETY: both sets are written before they are read.
        unsafe {
            libc::sigfillset(all.as_mut_ptr());
            libc::pthread_sigmask(libc::SIG_SETMASK, all.as_ptr(), previous.as_mut_ptr());
            Self(previous.assume_init())
        }
    }
}

impl Drop for SignalsBlocked {
    fn drop(&mut self) {
        // SAFETY: restores the mask this thread had.
        unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, &self.0, std::ptr::null_mut()) };
    }
}

pub(super) fn unblock_signals() {
    let mut none = MaybeUninit::uninit();
    // SAFETY: the set is written before it is read.
    unsafe {
        libc::sigemptyset(none.as_mut_ptr());
        libc::pthread_sigmask(libc::SIG_SETMASK, none.as_ptr(), std::ptr::null_mut());
    }
}

#[cfg(target_os = "linux")]
use linux::start;
#[cfg(target_os = "macos")]
use macos::start;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use portable::start;

/// A program in the form that exec takes.
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod exec {
    use std::{
        collections::BTreeMap,
        env,
        ffi::{CString, OsStr, c_char},
        io,
        os::unix::ffi::{OsStrExt, OsStringExt},
        path::Path,
        process::Command,
        ptr,
    };

    /// What `execvp` searches when the child has no PATH.
    const DEFAULT_PATH: &str = "/bin:/usr/bin";

    pub(super) struct Exec {
        /// Paths to try in turn. A name without a slash has one per PATH entry.
        pub(super) programs: Vec<CString>,
        pub(super) directory: Option<CString>,
        pub(super) arguments: Strings,
        pub(super) environment: Strings,
    }

    /// Owned strings with the null-terminated pointer array that exec reads.
    pub(super) struct Strings {
        pointers: Vec<*const c_char>,
        _owned: Vec<CString>,
    }

    impl Strings {
        pub(super) fn new(owned: Vec<CString>) -> Self {
            let pointers = owned
                .iter()
                .map(|text| text.as_ptr())
                .chain([ptr::null()])
                .collect();
            Self {
                pointers,
                _owned: owned,
            }
        }

        pub(super) fn as_ptr(&self) -> *const *const c_char {
            self.pointers.as_ptr()
        }
    }

    fn text(value: &OsStr) -> io::Result<CString> {
        Ok(CString::new(value.as_bytes())?)
    }

    impl Exec {
        pub(super) fn new(command: &Command) -> io::Result<Self> {
            let mut environment: Vec<_> = env::vars_os().collect();
            if command.get_envs().len() > 0 {
                let mut changed: BTreeMap<_, _> = environment.into_iter().collect();
                for (key, value) in command.get_envs() {
                    match value {
                        Some(value) => changed.insert(key.to_owned(), value.to_owned()),
                        None => changed.remove(key),
                    };
                }
                environment = changed.into_iter().collect();
            }
            let program = command.get_program();
            let programs = if program.as_bytes().contains(&b'/') {
                vec![text(program)?]
            } else {
                let path = environment
                    .iter()
                    .find(|(key, _)| key == "PATH")
                    .map_or(OsStr::new(DEFAULT_PATH), |(_, path)| path);
                candidates(program, path, command.get_current_dir())?
            };
            let arguments = [program]
                .into_iter()
                .chain(command.get_args())
                .map(text)
                .collect::<io::Result<_>>()?;
            let environment = environment
                .into_iter()
                .map(|(key, value)| {
                    let mut entry = key.into_vec();
                    entry.push(b'=');
                    entry.extend(value.into_vec());
                    Ok(CString::new(entry)?)
                })
                .collect::<io::Result<_>>()?;
            Ok(Self {
                programs,
                directory: command
                    .get_current_dir()
                    .map(|path| text(path.as_os_str()))
                    .transpose()?,
                arguments: Strings::new(arguments),
                environment: Strings::new(environment),
            })
        }
    }

    /// The child enters `directory` first, so relative PATH entries, an empty
    /// one included, start there.
    fn candidates(
        program: &OsStr,
        path: &OsStr,
        directory: Option<&Path>,
    ) -> io::Result<Vec<CString>> {
        env::split_paths(path)
            .map(|entry| {
                let entry = if entry.is_absolute() {
                    entry
                } else {
                    let mut base = env::current_dir()?;
                    base.extend(directory);
                    base.join(entry)
                };
                text(entry.join(program).as_os_str())
            })
            .collect()
    }

    /// `execvp` tries the next PATH entry after these errors.
    pub(super) fn try_next(error: libc::c_int) -> bool {
        matches!(
            error,
            libc::EACCES
                | libc::ENOENT
                | libc::ENOTDIR
                | libc::ESTALE
                | libc::ENODEV
                | libc::ETIMEDOUT
        )
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        ffi::{c_int, c_void},
        io,
        mem::MaybeUninit,
        os::fd::{AsRawFd, OwnedFd},
        process::Command,
        ptr,
        sync::atomic::{AtomicI32, Ordering},
    };

    use rustix::process::{Pid, WaitOptions, waitpid};

    use super::{
        Entry, Group, SignalsBlocked,
        exec::{Exec, try_next},
        unblock_signals,
    };

    const STACK: usize = 64 * 1024;

    struct Launch<'a> {
        exec: Exec,
        stdio: [Option<c_int>; 3],
        group: Group,
        entry: &'a AtomicI32,
        error: AtomicI32,
    }

    pub(super) fn start(
        command: &Command,
        stdio: &[Option<OwnedFd>; 3],
        group: Group,
        entry: &Entry,
    ) -> io::Result<Pid> {
        let launch = Launch {
            exec: Exec::new(command)?,
            stdio: stdio
                .each_ref()
                .map(|file| file.as_ref().map(AsRawFd::as_raw_fd)),
            group,
            entry: entry.group(),
            error: AtomicI32::new(0),
        };
        let mut stack = vec![MaybeUninit::<u128>::uninit(); STACK / size_of::<u128>()];
        let masked = SignalsBlocked::new();
        // SAFETY: the child runs `child` on its own stack in this process's
        // memory. CLONE_VFORK suspends this thread until the child has called
        // exec or ended, so `launch` and `stack` outlive its use of them. The
        // child has its own descriptor table and signal handlers.
        let process = unsafe {
            libc::clone(
                child,
                stack.as_mut_ptr_range().end.cast(),
                libc::CLONE_VM | libc::CLONE_VFORK | libc::SIGCHLD,
                (&raw const launch).cast_mut().cast(),
            )
        };
        let failed = io::Error::last_os_error();
        drop(masked);
        let Some(process) = Pid::from_raw(process.max(0)) else {
            return Err(failed);
        };
        match launch.error.load(Ordering::SeqCst) {
            0 => Ok(process),
            error => {
                // The guard must not signal this ID once it is reaped.
                entry
                    .group()
                    .store(super::super::guard::RESERVED, Ordering::SeqCst);
                let _ = rustix::io::retry_on_intr(|| waitpid(Some(process), WaitOptions::empty()));
                Err(io::Error::from_raw_os_error(error))
            }
        }
    }

    extern "C" fn child(launch: *mut c_void) -> c_int {
        // SAFETY: `start` passes its `Launch`, which outlives this call.
        unsafe {
            let launch = &*launch.cast::<Launch<'_>>();
            let error = execute(launch);
            launch.error.store(error, Ordering::SeqCst);
            libc::_exit(127)
        }
    }

    fn errno() -> c_int {
        io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    /// Returns only when the program could not start.
    ///
    /// # Safety
    ///
    /// Runs in the child, which shares the parent's memory: system calls only,
    /// with no lock and no allocation.
    unsafe fn execute(launch: &Launch<'_>) -> c_int {
        // SAFETY: every pointer comes from `launch`.
        unsafe {
            default_signals();
            let grouped = match launch.group {
                Group::Own => libc::setpgid(0, 0),
                Group::Session => libc::setsid(),
            };
            if grouped == -1 {
                return errno();
            }
            // The guard cannot act before this child calls exec, because the
            // child holds the pipe too. From here on it knows the group.
            launch.entry.store(libc::getpid(), Ordering::SeqCst);
            for (target, source) in launch.stdio.iter().enumerate() {
                if let Some(source) = source
                    && libc::dup2(*source, target as c_int) == -1
                {
                    return errno();
                }
            }
            if launch.group == Group::Session && libc::ioctl(0, libc::TIOCSCTTY, 0) == -1 {
                return errno();
            }
            if let Some(directory) = &launch.exec.directory
                && libc::chdir(directory.as_ptr()) == -1
            {
                return errno();
            }
            unblock_signals();
            let mut result = libc::ENOENT;
            for program in &launch.exec.programs {
                libc::execve(
                    program.as_ptr(),
                    launch.exec.arguments.as_ptr(),
                    launch.exec.environment.as_ptr(),
                );
                let error = errno();
                if !try_next(error) {
                    return error;
                }
                if result != libc::EACCES {
                    result = if error == libc::EACCES {
                        error
                    } else {
                        libc::ENOENT
                    };
                }
            }
            result
        }
    }

    /// Drop the host's handlers before signals are unblocked, because they
    /// would run in shared memory. Ignored signals stay ignored, apart from
    /// SIGPIPE, which Rust programs ignore and their children should not.
    ///
    /// # Safety
    ///
    /// Runs in the child, which has its own table of handlers.
    unsafe fn default_signals() {
        for signal in 1..=libc::SIGRTMAX() {
            let mut action = MaybeUninit::<libc::sigaction>::uninit();
            // SAFETY: a failed query leaves `action` unread.
            unsafe {
                if libc::sigaction(signal, ptr::null(), action.as_mut_ptr()) != 0 {
                    continue;
                }
                let handler = action.assume_init_ref().sa_sigaction;
                if handler == libc::SIG_DFL || handler == libc::SIG_IGN && signal != libc::SIGPIPE {
                    continue;
                }
                libc::signal(signal, libc::SIG_DFL);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        ffi::{CString, c_int},
        io,
        mem::MaybeUninit,
        os::fd::{AsRawFd, OwnedFd},
        process::Command,
        sync::atomic::Ordering,
    };

    use rustix::process::Pid;

    use super::{
        Entry, Group,
        exec::{Exec, Strings, try_next},
        portable,
    };

    const SHELL: &std::ffi::CStr = c"/bin/sh";

    fn checked(result: c_int) -> io::Result<()> {
        match result {
            0 => Ok(()),
            error => Err(io::Error::from_raw_os_error(error)),
        }
    }

    struct Actions(libc::posix_spawn_file_actions_t);

    impl Actions {
        fn new(exec: &Exec, stdio: &[Option<OwnedFd>; 3]) -> io::Result<Self> {
            let mut actions = MaybeUninit::uninit();
            // SAFETY: initialized by the first call and destroyed on drop.
            let mut actions = unsafe {
                checked(libc::posix_spawn_file_actions_init(actions.as_mut_ptr()))?;
                Self(actions.assume_init())
            };
            for (target, source) in stdio.iter().enumerate() {
                if let Some(source) = source {
                    // SAFETY: records two descriptor numbers.
                    checked(unsafe {
                        libc::posix_spawn_file_actions_adddup2(
                            &mut actions.0,
                            source.as_raw_fd(),
                            target as c_int,
                        )
                    })?;
                }
            }
            if let Some(directory) = &exec.directory {
                // SAFETY: copies the path.
                checked(unsafe {
                    libc::posix_spawn_file_actions_addchdir_np(&mut actions.0, directory.as_ptr())
                })?;
            }
            Ok(actions)
        }
    }

    impl Drop for Actions {
        fn drop(&mut self) {
            // SAFETY: initialized in `new`.
            unsafe { libc::posix_spawn_file_actions_destroy(&mut self.0) };
        }
    }

    struct Attributes(libc::posix_spawnattr_t);

    impl Attributes {
        /// A new process group, no blocked signals and the default SIGPIPE.
        fn new() -> io::Result<Self> {
            let mut attributes = MaybeUninit::uninit();
            let mut signals = MaybeUninit::uninit();
            // SAFETY: each value is initialized before it is used, and the
            // attributes are destroyed on drop.
            unsafe {
                checked(libc::posix_spawnattr_init(attributes.as_mut_ptr()))?;
                let mut attributes = Self(attributes.assume_init());
                let flags = libc::POSIX_SPAWN_SETPGROUP
                    | libc::POSIX_SPAWN_SETSIGDEF
                    | libc::POSIX_SPAWN_SETSIGMASK;
                checked(libc::posix_spawnattr_setflags(
                    &mut attributes.0,
                    flags as _,
                ))?;
                checked(libc::posix_spawnattr_setpgroup(&mut attributes.0, 0))?;
                libc::sigemptyset(signals.as_mut_ptr());
                checked(libc::posix_spawnattr_setsigmask(
                    &mut attributes.0,
                    signals.as_ptr(),
                ))?;
                libc::sigaddset(signals.as_mut_ptr(), libc::SIGPIPE);
                checked(libc::posix_spawnattr_setsigdefault(
                    &mut attributes.0,
                    signals.as_ptr(),
                ))?;
                Ok(attributes)
            }
        }
    }

    impl Drop for Attributes {
        fn drop(&mut self) {
            // SAFETY: initialized in `new`.
            unsafe { libc::posix_spawnattr_destroy(&mut self.0) };
        }
    }

    pub(super) fn start(
        command: &Command,
        stdio: &[Option<OwnedFd>; 3],
        group: Group,
        entry: &Entry,
    ) -> io::Result<Pid> {
        if group == Group::Session {
            // posix_spawn cannot give the child a controlling terminal.
            return portable::start(command, stdio, group, entry);
        }
        let exec = Exec::new(command)?;
        let actions = Actions::new(&exec, stdio)?;
        let attributes = Attributes::new()?;
        // SAFETY: every pointer is valid for the call. The kernel writes the
        // child's ID into the guard's table before the call returns, and a
        // killed process still finishes its system call.
        let spawn = |program: &CString, arguments: &Strings| unsafe {
            libc::posix_spawn(
                entry.group().as_ptr(),
                program.as_ptr(),
                &actions.0,
                &attributes.0,
                arguments.as_ptr().cast(),
                exec.environment.as_ptr().cast(),
            )
        };
        let mut result = libc::ENOENT;
        for program in &exec.programs {
            let mut error = spawn(program, &exec.arguments);
            if error == libc::ENOEXEC {
                // Like posix_spawnp, run a script without a #! line with sh.
                let arguments = [SHELL.to_owned(), program.clone()]
                    .into_iter()
                    .map(Ok)
                    .chain(command.get_args().map(|argument| {
                        use std::os::unix::ffi::OsStrExt;
                        CString::new(argument.as_bytes()).map_err(io::Error::from)
                    }))
                    .collect::<io::Result<_>>()?;
                error = spawn(&SHELL.to_owned(), &Strings::new(arguments));
            }
            if error == 0 {
                let process = entry.group().load(Ordering::SeqCst);
                return Ok(Pid::from_raw(process).expect("spawned process ID"));
            }
            entry
                .group()
                .store(super::super::guard::RESERVED, Ordering::SeqCst);
            if !try_next(error) {
                return checked(error).map(|()| unreachable!());
            }
            if result != libc::EACCES {
                result = if error == libc::EACCES {
                    error
                } else {
                    libc::ENOENT
                };
            }
        }
        Err(io::Error::from_raw_os_error(result))
    }
}

/// Uses the standard library, whose hook runs in a full copy of the process.
#[cfg(not(target_os = "linux"))]
mod portable {
    use std::{
        io,
        os::{fd::OwnedFd, unix::process::CommandExt},
        process::{Command, Stdio},
        sync::atomic::Ordering,
    };

    use rustix::process::{Pid, getpid, ioctl_tiocsctty, setpgid, setsid};

    use super::{Entry, Group};

    pub(super) fn start(
        command: &Command,
        stdio: &[Option<OwnedFd>; 3],
        group: Group,
        entry: &Entry,
    ) -> io::Result<Pid> {
        // A hook cannot be removed from a command, so use one per child.
        let mut launch = Command::new(command.get_program());
        launch.args(command.get_args());
        if let Some(directory) = command.get_current_dir() {
            launch.current_dir(directory);
        }
        for (key, value) in command.get_envs() {
            match value {
                Some(value) => launch.env(key, value),
                None => launch.env_remove(key),
            };
        }
        let stream = |file: &Option<OwnedFd>| {
            file.as_ref().map_or_else(
                || Ok(Stdio::inherit()),
                |file| file.try_clone().map(Stdio::from),
            )
        };
        let [stdin, stdout, stderr] = stdio;
        launch
            .stdin(stream(stdin)?)
            .stdout(stream(stdout)?)
            .stderr(stream(stderr)?);
        let id = entry.group();
        // SAFETY: Command installs fd 0 before this hook. It makes system
        // calls and stores one integer, without allocation or locking.
        unsafe {
            launch.pre_exec(move || {
                match group {
                    Group::Own => setpgid(None, None)?,
                    Group::Session => {
                        setsid()?;
                        ioctl_tiocsctty(rustix::stdio::stdin())?;
                    }
                }
                id.store(getpid().as_raw_nonzero().get(), Ordering::SeqCst);
                Ok(())
            });
        }
        let started = launch.spawn();
        if started.is_err() {
            id.store(super::super::guard::RESERVED, Ordering::SeqCst);
        }
        Ok(Pid::from_raw(started?.id() as i32).expect("spawned process ID"))
    }
}
