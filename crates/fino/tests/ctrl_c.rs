//! Ctrl-C as the `fino` command receives it: the first can be caught, a later
//! one is final, and the status is 130.
#![cfg(unix)]

use std::{
    fs,
    io::{self, Write},
    net::Shutdown,
    os::{
        fd::OwnedFd,
        unix::{net::UnixStream, process::CommandExt},
    },
    process::{Child, ChildStdin, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, kill_process, test_kill_process};
use tempfile::TempDir;

/// The longest a test waits for one step of a child.
const PATIENCE: Duration = Duration::from_secs(20);
/// Longer than the time in which a second SIGINT counts as the first again.
const LATER: Duration = Duration::from_millis(150);

/// The start of a script. `mark` creates a file that the test waits for.
const HEAD: &str = r#"-- fino: script
local ctx = ...
local fs = require("@fino/fs")
local process = require("@fino/process")
local task = require("@fino/task")
local function mark(name) fs.write(ctx, name, "") end
local function busy(seconds) local t = os.clock() while os.clock() - t < seconds do end end
local function spin() while true do end end
-- Waits for the Ctrl-C that the test sends, and catches it.
local function caught() pcall(function() mark("ready") spin() end) end
-- Catches every error for ever. The mark is made inside `pcall`.
local function stubborn(body)
    local marked = false
    while true do
        pcall(function()
            if not marked then marked = true mark("ready") end
            body()
        end)
    end
end
"#;

struct Fino {
    child: Child,
    dir: TempDir,
}

impl Fino {
    /// Starts `fino` in a new directory that holds `files`.
    fn start(files: &[(&str, &str)], args: &[&str]) -> Self {
        let dir = TempDir::new().unwrap();
        for (name, contents) in files {
            fs::write(dir.path().join(name), contents).unwrap();
        }
        let output = |name| fs::File::create(dir.path().join(name)).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_fino"));
        command
            .args(args)
            .current_dir(dir.path())
            .stdin(Stdio::piped())
            .stdout(output("stdout"))
            .stderr(output("stderr"));
        // A test run started in the background or under `nohup` can have
        // SIGINT ignored, and children inherit that.
        // SAFETY: `signal` is async-signal-safe.
        unsafe {
            command.pre_exec(|| {
                if libc::signal(libc::SIGINT, libc::SIG_DFL) == libc::SIG_ERR {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn().unwrap();
        Self { child, dir }
    }

    fn script(body: &str) -> Self {
        Self::start(&[("s.luau", &format!("{HEAD}{body}\n"))], &["s.luau"])
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    fn report(&self) -> String {
        format!(
            "stdout:\n{}\nstderr:\n{}",
            self.read("stdout"),
            self.read("stderr")
        )
    }

    /// Waits until `done`, and fails with the child's output if it never is.
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < PATIENCE, "no {what}\n{}", self.report());
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_for(&mut self, file: &str) {
        let path = self.path(file);
        self.until(file, |_| path.exists());
    }

    /// Waits for `text` on stdout.
    fn prints(&mut self, text: &str) {
        self.until(text, |fino| fino.read("stdout").contains(text));
    }

    fn signal(&self, signal: Signal) {
        kill_process(Pid::from_child(&self.child), signal).unwrap();
    }

    fn ctrl_c(&self) {
        self.signal(Signal::INT);
    }

    /// Ctrl-C, and a second one once the first has been handled.
    fn ctrl_c_twice(&self) {
        self.ctrl_c();
        thread::sleep(LATER);
        self.ctrl_c();
    }

    fn running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    fn status(&mut self) -> i32 {
        self.until("exit", |fino| !fino.running());
        let status = self.child.wait().unwrap();
        status
            .code()
            .unwrap_or_else(|| panic!("ended by {status}\n{}", self.report()))
    }

    fn ends_with(&mut self, expected: i32) {
        let status = self.status();
        assert_eq!(status, expected, "{}", self.report());
    }

    /// Whether the process whose ID is in `file` is gone.
    fn gone(&mut self, file: &str) {
        let pid = self.read(file).trim().parse().unwrap();
        let pid = Pid::from_raw(pid).unwrap();
        self.until("end of the child", |_| test_kill_process(pid).is_err());
    }

    fn temporary_entries(&self) -> usize {
        fs::read_dir(self.dir.path())
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_string_lossy().starts_with(".fino-")
            })
            .count()
    }
}

impl Drop for Fino {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn an_error_after_a_caught_ctrl_c_is_printed_and_the_status_is_130() {
    let mut fino = Fino::script("caught()\nerror(\"backup failed\", 0)");
    fino.wait_for("ready");
    fino.ctrl_c();
    fino.ends_with(130);
    assert!(
        fino.read("stderr").contains("backup failed"),
        "{}",
        fino.report()
    );
}

#[test]
fn a_second_ctrl_c_ends_a_loop_that_catches_the_first() {
    let mut fino = Fino::script("stubborn(spin)");
    fino.wait_for("ready");
    fino.ctrl_c();
    thread::sleep(Duration::from_millis(500));
    assert!(fino.running(), "one Ctrl-C ended it\n{}", fino.report());
    fino.ctrl_c();
    fino.ends_with(130);
}

#[test]
fn a_second_ctrl_c_ends_nested_protected_calls() {
    let mut fino = Fino::script("stubborn(function() pcall(function() pcall(spin) end) end)");
    fino.wait_for("ready");
    fino.ctrl_c_twice();
    fino.ends_with(130);
}

#[test]
fn a_second_ctrl_c_releases_what_a_scope_owns() {
    let mut fino = Fino::script(
        r#"task.scope(ctx, function(scope)
    process.spawn(ctx, scope, {"sh", "-c", "echo $$ > pid; : > started; exec sleep 30"})
    fs.temp_dir(ctx, scope, ".")
    while fs.metadata(ctx, "started") == nil do scope.wait(0.01) end
    stubborn(function() pcall(spin) end)
end)"#,
    );
    fino.wait_for("ready");
    assert_eq!(fino.temporary_entries(), 1);
    fino.ctrl_c_twice();
    fino.ends_with(130);
    fino.gone("pid");
    assert_eq!(fino.temporary_entries(), 0);
}

#[test]
fn a_second_ctrl_c_ends_a_loop_around_process_run() {
    let mut fino = Fino::script(
        r#"while true do
    pcall(ctx.process.run, {"sh", "-c", "echo $$ > pid; : > ready; exec sleep 30"})
end"#,
    );
    fino.wait_for("ready");
    fino.ctrl_c_twice();
    fino.ends_with(130);
    fino.gone("pid");
}

#[test]
fn a_sigint_sent_twice_at_once_leaves_the_clean_up_to_finish() {
    let mut fino = Fino::script("caught()\nbusy(0.5)\nmark(\"cleaned\")");
    fino.wait_for("ready");
    fino.ctrl_c();
    thread::sleep(Duration::from_millis(5));
    fino.ctrl_c();
    fino.ends_with(130);
    assert!(fino.path("cleaned").exists(), "{}", fino.report());
}

#[test]
fn a_ctrl_c_150_ms_after_the_first_is_a_second_one() {
    let mut fino = Fino::script("caught()\nmark(\"caught\")\nbusy(30)\nmark(\"cleaned\")");
    fino.wait_for("ready");
    fino.ctrl_c();
    thread::sleep(LATER);
    fino.wait_for("caught");
    fino.ctrl_c();
    fino.ends_with(130);
    assert!(!fino.path("cleaned").exists(), "{}", fino.report());
}

#[test]
fn sigterm_after_a_caught_ctrl_c_ends_with_143() {
    let mut fino = Fino::script("caught()\nmark(\"cleaned\")\nspin()");
    fino.wait_for("ready");
    fino.ctrl_c();
    fino.wait_for("cleaned");
    fino.signal(Signal::TERM);
    fino.ends_with(143);
}

/// A child that needs its whole grace period, and marks the SIGTERM that
/// starts it.
const STUBBORN_CHILD: &str = r#"task.scope(ctx, function(scope)
    local program = "echo $$ > pid; trap ': > asked' TERM; : > armed; while :; do sleep 0.05; done"
    process.spawn(ctx, scope, {"sh", "-c", program}, {grace = 1})
    while fs.metadata(ctx, "armed") == nil do scope.wait(0.01) end
    mark("ready")
"#;

#[test]
fn ctrl_c_after_process_exit_keeps_the_status_and_the_grace_period() {
    let mut fino = Fino::script(&format!("{STUBBORN_CHILD}    process.exit(ctx, 7)\nend)"));
    fino.wait_for("asked");
    let asked = Instant::now();
    fino.ctrl_c_twice();
    thread::sleep(LATER);
    fino.ctrl_c();
    fino.ends_with(7);
    assert!(asked.elapsed() > Duration::from_millis(700), "cut short");
    fino.gone("pid");
}

#[test]
fn ctrl_c_after_sigterm_keeps_143_and_the_grace_period() {
    let mut fino = Fino::script(&format!("{STUBBORN_CHILD}    scope.wait(30)\nend)"));
    fino.wait_for("ready");
    fino.signal(Signal::TERM);
    fino.wait_for("asked");
    let asked = Instant::now();
    thread::sleep(LATER);
    fino.ctrl_c();
    fino.ends_with(143);
    assert!(asked.elapsed() > Duration::from_millis(700), "cut short");
    fino.gone("pid");
}

#[test]
fn a_ctrl_c_status_wins_over_a_closed_standard_output() {
    let dir = TempDir::new().unwrap();
    let body = r#"local sio = require("@fino/io")
caught()
while true do sio.write_line(ctx, "x") end"#;
    fs::write(dir.path().join("s.luau"), format!("{HEAD}{body}\n")).unwrap();
    let (output, stdout) = Output::new();
    let mut command = Command::new(env!("CARGO_BIN_EXE_fino"));
    command
        .arg("s.luau")
        .current_dir(dir.path())
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::null());
    // SAFETY: `signal` is async-signal-safe.
    unsafe {
        command.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            Ok(())
        });
    }
    let mut fino = Fino {
        child: command.spawn().unwrap(),
        dir,
    };
    fino.wait_for("ready");
    output.close();
    fino.ctrl_c();
    fino.ends_with(130);
}

#[test]
fn a_second_ctrl_c_ends_catching_handlers_and_callbacks() {
    let bodies = [
        "while true do xpcall(function() mark(\"ready\") spin() end, spin) end",
        "stubborn(function() coroutine.wrap(function() while true do pcall(spin) end end)() end)",
        "stubborn(function() table.sort({3, 2, 1}, function(a, b) pcall(spin) return a < b end) end)",
        "stubborn(function() string.gsub(\"aaaa\", \"a\", function() pcall(spin) end) end)",
    ];
    thread::scope(|threads| {
        for body in bodies {
            threads.spawn(move || {
                let mut fino = Fino::script(body);
                fino.wait_for("ready");
                fino.ctrl_c_twice();
                fino.ends_with(130);
            });
        }
    });
}

#[test]
fn a_later_task_run_error_after_a_caught_ctrl_c_ends_with_130() {
    let script = format!("{HEAD}caught()\nerror(\"backup failed\", 0)\n");
    let mut fino = Fino::start(
        &[
            ("fino.toml", "version = 1\n[tasks.t]\nfile = \"t.luau\"\n"),
            ("t.luau", &script),
        ],
        &["tasks", "run", "t"],
    );
    fino.wait_for("ready");
    fino.ctrl_c();
    fino.ends_with(130);
    assert!(
        fino.read("stderr").contains("backup failed"),
        "{}",
        fino.report()
    );
}

#[test]
fn a_second_ctrl_c_ends_a_catching_test() {
    let mut fino = Fino::start(
        &[(
            "a.test.luau",
            r#"return {catches = function(ctx)
    local marked = false
    while true do
        pcall(function()
            if not marked then
                marked = true
                require("@fino/fs").write(ctx, "ready", "")
            end
            while true do end
        end)
    end
end}
"#,
        )],
        &["test"],
    );
    fino.wait_for("ready");
    fino.ctrl_c_twice();
    fino.ends_with(130);
}

/// A standard output that the test can close under the child. Dropping the
/// reading end of a pipe is not enough: a child that another test starts at
/// the same moment can inherit it and keep it open. Shutting down the socket's
/// writing side closes it whoever holds it.
struct Output {
    _reader: UnixStream,
    writer: UnixStream,
}

impl Output {
    fn new() -> (Self, Stdio) {
        let (reader, writer) = UnixStream::pair().unwrap();
        let child = Stdio::from(OwnedFd::from(writer.try_clone().unwrap()));
        let output = Self {
            _reader: reader,
            writer,
        };
        (output, child)
    }

    fn close(&self) {
        self.writer.shutdown(Shutdown::Write).unwrap();
    }
}

/// A prompt that reads its lines from a pipe.
struct Prompt {
    fino: Fino,
    input: ChildStdin,
}

impl Prompt {
    fn start() -> Self {
        let mut fino = Fino::start(&[], &["-i", "-e", "return"]);
        let input = fino.child.stdin.take().unwrap();
        let mut prompt = Self { fino, input };
        prompt.line(r#"fs = require("@fino/fs"); task = require("@fino/task") print("up" .. 1)"#);
        prompt.fino.prints("up1");
        prompt
    }

    fn line(&mut self, line: &str) {
        writeln!(self.input, "{line}").unwrap();
    }

    /// Runs `line`, which creates the file `ready` from code it protects.
    fn start_line(&mut self, line: &str) {
        let _ = fs::remove_file(self.fino.path("ready"));
        self.line(line);
        self.fino.wait_for("ready");
    }

    fn end(mut self) -> Fino {
        drop(self.input);
        self.fino.ends_with(0);
        self.fino
    }
}

const SPIN: &str = r#"fs.write(ctx, "ready", "") while true do end"#;

#[test]
fn a_prompt_goes_on_after_ctrl_c_and_ends_a_catching_loop_at_the_second() {
    let mut prompt = Prompt::start();
    prompt.start_line(&format!("pcall(function() {SPIN} end)"));
    prompt.fino.ctrl_c();
    prompt.line(r#"print("next" .. 1)"#);
    prompt.fino.prints("next1");

    prompt.start_line(SPIN);
    prompt.fino.ctrl_c();
    prompt.line(r#"print("next" .. 2)"#);
    prompt.fino.prints("next2");

    prompt.start_line(&format!("while true do pcall(function() {SPIN} end) end"));
    prompt.fino.ctrl_c_twice();
    prompt.line(r#"print("next" .. 3)"#);
    prompt.fino.prints("next3");
    prompt.end();
}

#[test]
fn each_evaluation_at_a_prompt_can_catch_its_first_ctrl_c() {
    let mut prompt = Prompt::start();
    // The loop after `pcall` is where a final Ctrl-C would be raised again.
    let line =
        format!("pcall(function() {SPIN} end) for _ = 1, 9 do end went_on = (went_on or 0) + 1");
    for _ in 0..2 {
        prompt.start_line(&line);
        thread::sleep(LATER);
        prompt.fino.ctrl_c();
    }
    prompt.line(r#"print("went_on=" .. went_on)"#);
    prompt.fino.prints("went_on=2");
    prompt.end();
}

/// A task waits and another catches every error. The scope still closes, so a
/// handle that outlived it starts no more tasks.
#[test]
fn a_second_ctrl_c_still_closes_the_scope() {
    let mut prompt = Prompt::start();
    prompt.start_line(
        r#"task.scope(ctx, function(scope) saved = scope
scope.spawn(function() scope.wait(30) end)
scope.spawn(function() while true do pcall(function() fs.write(ctx, "ready", "") while true do end end) end end)
end)"#,
    );
    prompt.fino.ctrl_c_twice();
    prompt.line(r#"print("closed=" .. tostring(not pcall(saved.spawn, function() end)))"#);
    prompt.fino.prints("closed=");
    let fino = prompt.end();
    assert!(
        fino.read("stdout").contains("closed=true"),
        "{}",
        fino.report()
    );
}

#[test]
fn a_ctrl_c_at_a_prompt_does_not_decide_a_later_status() {
    let (output, stdout) = Output::new();
    let mut command = Command::new(env!("CARGO_BIN_EXE_fino"));
    let dir = TempDir::new().unwrap();
    command
        .args(["-i", "-e", "return"])
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(stdout)
        .stderr(Stdio::null());
    // SAFETY: `signal` is async-signal-safe.
    unsafe {
        command.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            Ok(())
        });
    }
    let mut fino = Fino {
        child: command.spawn().unwrap(),
        dir,
    };
    let mut input = fino.child.stdin.take().unwrap();
    writeln!(input, r#"fs = require("@fino/fs"); {SPIN}"#).unwrap();
    fino.wait_for("ready");
    fino.ctrl_c();
    writeln!(input, r#"fs.write(ctx, "back", "")"#).unwrap();
    fino.wait_for("back");
    // The prompt's next result has no reader, which is status 141.
    output.close();
    writeln!(input, "1 + 1").unwrap();
    drop(input);
    fino.ends_with(141);
}
