//! Finds and ends every process that a sample started.
//!
//! Each command of a sample leads its own session. Fino puts a child in a new
//! process group, but the child stays in the session. Killing the group of the
//! command would miss it.
use std::{
    collections::BTreeSet,
    env,
    io::{self, BufRead, Write},
    os::unix::process::CommandExt,
    process::{Child, ChildStdin, Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, kill_process, setsid};

const WATCHDOG: &str = "FINO_DOCS_WATCHDOG";

struct Process {
    pid: i32,
    parent: i32,
    zombie: bool,
    command: String,
}

fn processes() -> Vec<Process> {
    let output = Command::new("ps")
        .args(["-A", "-ww", "-o", "pid=,ppid=,stat=,args="])
        .output()
        .expect("run ps");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some(Process {
                pid: words.next()?.parse().ok()?,
                parent: words.next()?.parse().ok()?,
                zombie: words.next()?.starts_with('Z'),
                command: words.collect::<Vec<_>>().join(" "),
            })
        })
        .collect()
}

/// Command lines of the running processes that contain `text`.
pub fn running(text: &str) -> Vec<String> {
    processes()
        .into_iter()
        .filter(|process| !process.zombie && process.command.contains(text))
        .map(|process| process.command)
        .collect()
}

/// `getsid` of rustix panics for a kernel thread, which has session 0.
#[cfg(target_os = "linux")]
fn session_of(pid: i32) -> Option<i32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name in parentheses can contain spaces. State, parent, group and
    // session follow it.
    let (_, fields) = stat.rsplit_once(')')?;
    fields.split_whitespace().nth(3)?.parse().ok()
}

#[cfg(not(target_os = "linux"))]
fn session_of(pid: i32) -> Option<i32> {
    let session = rustix::process::getsid(Some(Pid::from_raw(pid)?)).ok()?;
    Some(session.as_raw_nonzero().get())
}

/// Processes of the session, and descendants in a session of their own, as a
/// pseudoterminal has.
fn members(session: i32) -> Vec<Process> {
    let all = processes();
    let mut found: BTreeSet<i32> = all
        .iter()
        .filter(|process| session_of(process.pid) == Some(session))
        .map(|process| process.pid)
        .collect();
    loop {
        let before = found.len();
        for process in &all {
            if found.contains(&process.parent) {
                found.insert(process.pid);
            }
        }
        if found.len() == before {
            break;
        }
    }
    all.into_iter()
        .filter(|process| !process.zombie && found.contains(&process.pid))
        .collect()
}

fn signal(processes: &[Process], signal: Signal) {
    for pid in processes.iter().filter_map(|p| Pid::from_raw(p.pid)) {
        let _ = kill_process(pid, signal);
    }
}

fn names(processes: &[Process]) -> String {
    let names: Vec<&str> = processes.iter().map(|p| p.command.as_str()).collect();
    names.join(", ")
}

/// Waits until the session is empty and returns what is left after `limit`.
fn settle(session: i32, limit: Duration) -> Vec<Process> {
    let start = Instant::now();
    loop {
        let left = members(session);
        if left.is_empty() || start.elapsed() > limit {
            return left;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn kill(session: i32) {
    let start = Instant::now();
    loop {
        let left = members(session);
        if left.is_empty() {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "cannot stop {}",
            names(&left)
        );
        signal(&left, Signal::KILL);
        thread::sleep(Duration::from_millis(20));
    }
}

/// A command of a sample. Dropping it kills everything that it started.
pub struct Sample {
    pub child: Child,
    session: i32,
}

impl Sample {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        let watchdog = watchdog_input();
        // The sample registers itself. If this test dies during the spawn, the
        // watchdog still reads the line, because the sample has the pipe open.
        // SAFETY: the closure only makes system calls and does not allocate.
        unsafe {
            command.pre_exec(move || {
                let session = setsid()?.as_raw_nonzero().get();
                tell(watchdog, '+', session)
            });
        }
        let child = command.spawn()?;
        let session = i32::try_from(child.id()).unwrap();
        Ok(Self { child, session })
    }

    /// The command has ended. Whatever else it started must be gone as well.
    pub fn finished(&mut self) -> Result<(), String> {
        let left = settle(self.session, Duration::from_secs(1));
        kill(self.session);
        if left.is_empty() {
            return Ok(());
        }
        Err(format!("the block left this running: {}", names(&left)))
    }

    /// Presses Ctrl-C and expects the command and its children to end.
    pub fn interrupt(&mut self) -> Result<(), String> {
        signal(&members(self.session), Signal::INT);
        let start = Instant::now();
        while self.child.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(10)
        {
            thread::sleep(Duration::from_millis(20));
        }
        let left = settle(self.session, Duration::from_secs(1));
        kill(self.session);
        let _ = self.child.wait();
        if left.is_empty() {
            return Ok(());
        }
        Err(format!("Ctrl-C left this running: {}", names(&left)))
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        kill(self.session);
        let _ = self.child.wait();
        tell(watchdog_input(), '-', self.session).expect("the watchdog is running");
    }
}

/// Another copy of this test binary ends the samples when the test is
/// interrupted or killed. It notices when its standard input closes.
fn watchdog_input() -> &'static ChildStdin {
    static INPUT: OnceLock<ChildStdin> = OnceLock::new();
    INPUT.get_or_init(|| {
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args(["--exact", "processes::watchdog"])
            .env(WATCHDOG, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .process_group(0);
        command.spawn().unwrap().stdin.take().unwrap()
    })
}

/// Adds (`+`) or removes (`-`) a session. It does not allocate, because a
/// sample calls it between fork and exec.
fn tell(watchdog: &ChildStdin, sign: char, session: i32) -> io::Result<()> {
    let mut line = [0; 16];
    let mut rest = &mut line[..];
    writeln!(rest, "{sign}{session}")?;
    let left = rest.len();
    rustix::io::write(watchdog, &line[..line.len() - left])?;
    Ok(())
}

/// Does nothing in a normal test run.
#[test]
fn watchdog() {
    if env::var_os(WATCHDOG).is_none() {
        return;
    }
    let mut sessions = BTreeSet::new();
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let (sign, session) = line.split_at(1);
        let session: i32 = session.parse().unwrap();
        if sign == "+" {
            sessions.insert(session);
        } else {
            sessions.remove(&session);
        }
    }
    for session in sessions {
        kill(session);
    }
}
