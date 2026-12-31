#![cfg(any(target_os = "macos", target_os = "linux"))]
//! No child outlives Fino, however Fino ends. Each child and its background
//! program hold a FIFO open for writing. End of file means all have gone.

use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use rustix::{
    fs::{Mode, OFlags, open},
    process::{Pid, Signal, kill_process},
};

const LIMIT: Duration = Duration::from_secs(10);

/// A shell with a background program. It reports `r` when both have started.
const FAMILY: &str = r#"exec 3>"$1"; /bin/sleep 60 & printf r >&3; wait"#;

const STARTS: [(&str, &str); 7] = [
    (
        "run",
        r#"process.run(ctx, {"/bin/sh", "-c", family, "sh", fifo})"#,
    ),
    ("shell", "process.shell(ctx, family, {fifo})"),
    (
        "run in a task",
        "task.scope(ctx, function() process.shell(ctx, family, {fifo}) end)",
    ),
    (
        // In a task, this still holds up the script.
        "run inside a deadline",
        "task.with_timeout(ctx, 60, function() process.shell(ctx, family, {fifo}) end)",
    ),
    (
        "spawn",
        r#"task.scope(ctx, function(scope)
            process.spawn(ctx, scope, {"/bin/sh", "-c", family, "sh", fifo}).wait()
        end)"#,
    ),
    (
        "pipeline",
        r#"task.scope(ctx, function(scope)
            process.pipeline(ctx, scope, {{"/bin/cat"}, {"/bin/sh", "-c", family, "sh", fifo}}).wait()
        end)"#,
    ),
    (
        "spawn_pty",
        r#"task.scope(ctx, function(scope)
            process.spawn_pty(ctx, scope, {"/bin/sh", "-c", family, "sh", fifo}).wait()
        end)"#,
    ),
];

struct Fixture {
    root: tempfile::TempDir,
    fifo: PathBuf,
    witness: File,
}

impl Fixture {
    fn new() -> io::Result<Self> {
        let root = tempfile::tempdir()?;
        let fifo = root.path().join("witness");
        assert!(Command::new("mkfifo").arg(&fifo).status()?.success());
        let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let witness = File::from(open(&fifo, flags, Mode::empty())?);
        Ok(Self {
            root,
            fifo,
            witness,
        })
    }

    fn command(&self, body: &str) -> io::Result<Command> {
        let script = self.root.path().join("main.luau");
        fs::write(
            &script,
            format!(
                "-- fino: script\nlocal ctx, args = ...\n\
                 local fs = require(\"@fino/fs\")\n\
                 local io = require(\"@fino/io\")\n\
                 local process = require(\"@fino/process\")\n\
                 local task = require(\"@fino/task\")\n\
                 local fifo, family = args[1], args[2]\n{body}\n"
            ),
        )?;
        let mut command = Command::new(env!("CARGO_BIN_EXE_fino"));
        command
            .arg(script)
            .arg(&self.fifo)
            .arg(FAMILY)
            .current_dir(self.root.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Ok(command)
    }

    /// Read what the children wrote so far, waiting for at least one byte.
    fn wait_for(&mut self, expected: &[u8]) {
        let started = Instant::now();
        let mut seen = Vec::new();
        let mut buffer = [0; 16];
        while seen.len() < expected.len() {
            match self.witness.read(&mut buffer) {
                Ok(count) => seen.extend_from_slice(&buffer[..count]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => panic!("{error}"),
            }
            assert!(started.elapsed() < LIMIT, "only read {seen:?}");
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(seen, expected);
    }

    /// What the children still write until the last of them has ended.
    fn rest(&mut self) -> Vec<u8> {
        let started = Instant::now();
        let mut seen = Vec::new();
        while let Err(error) = self.witness.read_to_end(&mut seen) {
            assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
            assert!(started.elapsed() < LIMIT);
            thread::sleep(Duration::from_millis(5));
        }
        seen
    }

    /// Wait until no process holds the FIFO open.
    fn assert_no_child_left(&mut self, case: &str) {
        let started = Instant::now();
        let mut buffer = [0; 16];
        loop {
            match self.witness.read(&mut buffer) {
                Ok(0) => return,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => panic!("{case}: {error}"),
            }
            assert!(started.elapsed() < LIMIT, "{case}: a child is still alive");
            thread::sleep(Duration::from_millis(2));
        }
    }
}

fn signal(child: &Child, signal: Signal) {
    let process = Pid::from_raw(child.id() as i32).unwrap();
    kill_process(process, signal).unwrap();
}

fn temporary_directories(root: &Path) -> io::Result<usize> {
    let entries = fs::read_dir(root)?.collect::<io::Result<Vec<_>>>()?;
    Ok(entries.iter().filter(|entry| entry.path().is_dir()).count())
}

#[test]
fn no_child_outlives_a_killed_fino() -> io::Result<()> {
    for (name, start) in STARTS {
        let mut fixture = Fixture::new()?;
        let mut fino = fixture.command(start)?.spawn()?;
        fixture.wait_for(b"r");
        signal(&fino, Signal::KILL);
        assert_eq!(fino.wait()?.signal(), Some(9), "{name}");
        fixture.assert_no_child_left(name);
    }
    Ok(())
}

#[test]
fn an_ended_fino_releases_its_scopes_and_leaves_no_child() -> io::Result<()> {
    for (name, start) in STARTS {
        for (sent, status) in [(Signal::TERM, 143), (Signal::INT, 130)] {
            let mut fixture = Fixture::new()?;
            let body = format!(
                "task.scope(ctx, function(scope)\nfs.temp_dir(ctx, scope, \".\")\n{start}\nend)"
            );
            let fino = fixture.command(&body)?.spawn()?;
            fixture.wait_for(b"r");
            assert_eq!(temporary_directories(fixture.root.path())?, 1, "{name}");
            signal(&fino, sent);
            let output = fino.wait_with_output()?;
            assert_eq!(output.status.code(), Some(status), "{name}: {output:?}");
            assert_eq!(temporary_directories(fixture.root.path())?, 0, "{name}");
            fixture.assert_no_child_left(name);
        }
    }
    Ok(())
}

#[test]
fn a_failed_call_stops_programs_that_outlived_the_direct_child() -> io::Result<()> {
    // The direct child has ended each time. The background program still
    // holds stdout, which keeps the call from completing.
    let task = ("task.scope(ctx, function()", "end)");
    for (options, kind, (begin, end)) in [
        ("{timeout = 0.1}", "timeout", ("", "")),
        ("nil", "pipe-open-after-exit", ("", "")),
        ("{timeout = 0.1}", "timeout", task),
        ("nil", "pipe-open-after-exit", task),
    ] {
        let mut fixture = Fixture::new()?;
        let body = format!(
            r#"{begin}
local source = 'exec 3>"$1"; /bin/sleep 60 & printf r >&3; exit 0'
local ok, failure = pcall(process.shell, ctx, source, {{fifo}}, {options})
assert(not ok and string.find(tostring(failure), "{kind}", 1, true), tostring(failure))
print("failed")
io.read_line(ctx)
{end}"#
        );
        let mut fino = fixture.command(&body)?.stdin(Stdio::piped()).spawn()?;
        let mut line = String::new();
        BufReader::new(fino.stdout.take().unwrap()).read_line(&mut line)?;
        // Fino is still running, so only the failed call can stop the program.
        if line != "failed\n" {
            panic!("{:?}", fino.wait_with_output()?);
        }
        fixture.wait_for(b"r");
        fixture.assert_no_child_left(kind);
        assert!(fino.try_wait()?.is_none());
        drop(fino.stdin.take());
        assert!(fino.wait()?.success());
    }
    Ok(())
}

// The shell reports before it starts its program, so the kill often lands
// while the program is being forked. One signal to the group missed it in 78
// of 600 tries on macOS 15.
#[test]
fn cancelling_a_scope_stops_a_program_that_is_being_started() -> io::Result<()> {
    let mut fixture = Fixture::new()?;
    let body = r#"local source = '(exec 3>"$1"; printf r; /bin/sleep 60) & wait'
for _ = 1, 100 do
    local status = task.scope(ctx, function(scope)
        local child = process.spawn_shell(ctx, scope, source, {fifo})
        assert(child.read_stdout(1) == "r")
        scope.cancel()
    end)
    assert(status == "cancelled")
end
print("cancelled")
io.read_line(ctx)"#;
    let mut fino = fixture.command(body)?.stdin(Stdio::piped()).spawn()?;
    let mut line = String::new();
    BufReader::new(fino.stdout.take().unwrap()).read_line(&mut line)?;
    if line != "cancelled\n" {
        panic!("{:?}", fino.wait_with_output()?);
    }
    fixture.assert_no_child_left("cancelled scope");
    assert!(fino.try_wait()?.is_none());
    drop(fino.stdin.take());
    assert!(fino.wait()?.success());
    Ok(())
}

#[test]
fn cancelling_a_task_stops_its_command_with_every_program_in_the_group() -> io::Result<()> {
    let cancel_task = r#"task.scope(ctx, function(scope)
    local running = scope.spawn(function() process.shell(ctx, family, {fifo}) error("unreachable") end)
    ready(scope)
    assert(running.cancel())
    -- The scope is still open, so it has not stopped anything.
    stopped()
end)"#;
    let cancel_scope = r#"assert(task.scope(ctx, function(scope)
    scope.spawn(function() process.shell(ctx, family, {fifo}) error("unreachable") end)
    ready(scope)
    scope.cancel()
end) == "cancelled")
stopped()"#;
    let failed_scope = r#"local ok, failure = pcall(task.scope, ctx, function(scope)
    scope.spawn(function() process.shell(ctx, family, {fifo}) error("unreachable") end)
    ready(scope)
    error("other task")
end)
assert(not ok and string.find(tostring(failure), "other task", 1, true))
stopped()"#;
    let deadline = r#"local ok, failure = pcall(task.with_timeout, ctx, 1, function()
    task.scope(ctx, function() process.shell(ctx, family, {fifo}) end)
end)
assert(not ok and string.find(tostring(failure), "deadline exceeded", 1, true))
stopped()"#;
    for (name, body) in [
        ("task", cancel_task),
        ("scope", cancel_scope),
        ("failure", failed_scope),
        ("deadline", deadline),
    ] {
        let mut fixture = Fixture::new()?;
        let body = format!(
            "local function ready(scope: task.Scope) scope.wait(1) end\n\
             local function stopped() print(\"stopped\") io.read_line(ctx) end\n{body}"
        );
        let mut fino = fixture.command(&body)?.stdin(Stdio::piped()).spawn()?;
        let mut line = String::new();
        BufReader::new(fino.stdout.take().unwrap()).read_line(&mut line)?;
        if line != "stopped\n" {
            panic!("{name}: {:?}", fino.wait_with_output()?);
        }
        fixture.wait_for(b"r");
        fixture.assert_no_child_left(name);
        assert!(fino.try_wait()?.is_none(), "{name}");
        drop(fino.stdin.take());
        assert!(fino.wait()?.success(), "{name}");
    }
    Ok(())
}

#[test]
fn a_script_that_exits_stops_the_commands_of_its_tasks() -> io::Result<()> {
    let mut fixture = Fixture::new()?;
    let body = r#"task.scope(ctx, function(scope)
    scope.spawn(function() process.shell(ctx, family, {fifo}) end)
    scope.wait(1)
    process.exit(ctx, 3)
end)"#;
    let output = fixture.command(body)?.output()?;
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    fixture.wait_for(b"r");
    fixture.assert_no_child_left("exit");
    Ok(())
}

#[test]
fn a_completed_call_leaves_its_background_programs_running() -> io::Result<()> {
    let mut fixture = Fixture::new()?;
    let body = r#"local source = [[
exec 3>"$1"
(while test -e "$2"; do sleep 0.02; done; printf done >&3) >/dev/null 2>&1 &
]]
fs.write(ctx, "hold", "")
assert(process.shell(ctx, source, {fifo, "hold"}).success)"#;
    let output: Output = fixture.command(body)?.output()?;
    assert!(output.status.success(), "{output:?}");
    // Long enough for the guard to act, if it wrongly did.
    thread::sleep(Duration::from_millis(200));
    fs::remove_file(fixture.root.path().join("hold"))?;
    fixture.wait_for(b"done");
    Ok(())
}

#[test]
fn sigterm_ends_a_script_that_catches_its_interruption() -> io::Result<()> {
    for body in [
        "pcall(process.shell, ctx, family, {fifo})\nerror(\"after\")",
        "while true do pcall(process.shell, ctx, family, {fifo}) end",
        "pcall(process.shell, ctx, family, {fifo})\n\
         while true do pcall(function() while true do end end) end",
    ] {
        let mut fixture = Fixture::new()?;
        let fino = fixture.command(body)?.spawn()?;
        fixture.wait_for(b"r");
        signal(&fino, Signal::TERM);
        let output = fino.wait_with_output()?;
        assert_eq!(output.status.code(), Some(143), "{body}: {output:?}");
        fixture.assert_no_child_left(body);
    }
    Ok(())
}

// Opening a FIFO that nobody writes to does not return. `timeout` and similar
// tools signal twice in a row, which counts once.
#[test]
fn a_second_sigterm_ends_a_native_call_that_does_not_return() -> io::Result<()> {
    let fixture = Fixture::new()?;
    let blocked = fixture.root.path().join("blocked");
    assert!(Command::new("mkfifo").arg(&blocked).status()?.success());
    let mut fino = fixture
        .command("print(\"ready\")\nfs.read(ctx, \"blocked\")")?
        .spawn()?;
    let mut line = String::new();
    BufReader::new(fino.stdout.take().unwrap()).read_line(&mut line)?;
    assert_eq!(line, "ready\n");
    thread::sleep(Duration::from_millis(100));
    signal(&fino, Signal::TERM);
    signal(&fino, Signal::TERM);
    thread::sleep(Duration::from_millis(1_200));
    assert!(fino.try_wait()?.is_none());
    signal(&fino, Signal::TERM);
    assert_eq!(fino.wait()?.code(), Some(143));
    Ok(())
}

#[test]
fn an_ignored_sigterm_stays_ignored() -> io::Result<()> {
    let output = Command::new("/bin/sh")
        .args(["-c", "trap '' TERM; exec \"$1\" -e \"$2\"", "sh"])
        .arg(env!("CARGO_BIN_EXE_fino"))
        .arg(
            "local ctx = ... local p = require(\"@fino/process\") \
             p.shell(ctx, \"kill -TERM $1\", {tostring(p.id(ctx))}) print(\"finished\")",
        )
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"finished\n");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn the_guard_holds_little_memory_and_ends_with_the_script() -> io::Result<()> {
    let fixture = Fixture::new()?;
    let body = r#"local data = buffer.create(64 * 1024 * 1024)
buffer.fill(data, 0, 1)
process.run(ctx, {"/bin/true"})
buffer.fill(data, 0, 2)
local source = [[
for pid in $(cat /proc/$1/task/$1/children); do
    if test "$(cat /proc/$pid/comm)" = child-guard; then
        echo $pid $(awk '/^Private_Dirty/ {print $2}' /proc/$pid/smaps_rollup)
    fi
done
]]
print(process.shell(ctx, source, {tostring(process.id(ctx))}).stdout)"#;
    let output = fixture.command(body)?.output()?;
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let (guard, memory) = text.trim().split_once(' ').expect(&text);
    let memory: u64 = memory.parse().unwrap();
    assert!(memory < 32 * 1024, "the guard holds {memory} KiB");
    assert!(!Path::new("/proc").join(guard).exists(), "guard {guard}");
    Ok(())
}

#[test]
fn a_terminal_runs_a_script_without_an_interpreter_line() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new()?;
    let script = fixture.root.path().join("plain");
    fs::write(&script, "echo \"$0 $1\"\n")?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    let body = r#"task.scope(ctx, function(scope)
    local terminal = process.spawn_pty(ctx, scope, {"./plain", "argument"})
    print(terminal.read())
    terminal.wait()
end)"#;
    let output = fixture.command(body)?.output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("plain argument"), "{output:?}");
    Ok(())
}

#[test]
fn a_deleted_working_directory_does_not_stop_the_path_search() -> io::Result<()> {
    let fixture = Fixture::new()?;
    let body = r#"fs.rmdir(ctx, "gone")
print(process.run(ctx, {"echo", "found"}, {env = {PATH = "/usr/bin:/bin:"}}).stdout)"#;
    let mut fino = fixture.command(&body.replace("\"gone\"", "args[1] .. \"-gone\""))?;
    let gone = PathBuf::from(format!("{}-gone", fixture.fifo.display()));
    fs::create_dir(&gone)?;
    let output = fino.current_dir(gone).output()?;
    assert_eq!(output.stdout, b"found\n\n", "{output:?}");
    Ok(())
}

#[test]
fn sigterm_ends_a_repl_with_or_without_an_evaluation() -> io::Result<()> {
    for evaluating in [true, false] {
        let mut fino = Command::new(env!("CARGO_BIN_EXE_fino"))
            .args(["-i", "-e", "local started = true"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut input = fino.stdin.take().unwrap();
        let source = if evaluating {
            "print(\"ready\") while true do end\n"
        } else {
            "print(\"ready\")\n"
        };
        io::Write::write_all(&mut input, source.as_bytes())?;
        let mut lines = BufReader::new(fino.stdout.take().unwrap()).lines();
        while lines.next().transpose()?.expect("ready") != "ready" {}
        thread::sleep(Duration::from_millis(50));
        signal(&fino, Signal::TERM);
        assert_eq!(fino.wait()?.code(), Some(143), "evaluating: {evaluating}");
    }
    Ok(())
}

/// A program with a helper in another process group, which only the program
/// itself can stop. It does so on SIGTERM, after writing more than a pipe holds.
/// A program in a terminal gets SIGHUP too when Fino is killed.
/// It reports `r` once the helper has left the group.
const HELPED: &str = r#"exec 3>"$1"
perl -e 'setpgrp(0, 0); exec "/bin/sleep", "60"' & helper=$!
# A terminal can send HUP while the program handles TERM.
trap '[ $busy ] || { busy=1; head -c 200000 /dev/zero; kill $helper; printf c >&3; exit 0; }' TERM HUP
until kill -0 -$helper 2>/dev/null; do :; done
printf r >&3
while :; do wait; done"#;

/// Long, because Fino has to go on as soon as everything has ended.
fn with_grace(start: &str) -> String {
    format!(
        "local options = {{grace = 30}}\nlocal source = [==[{HELPED}]==]\n\
         local argv = {{\"/bin/sh\", \"-c\", source, \"sh\", fifo}}\n{start}"
    )
}

/// `/bin/sh` ends at SIGTERM. The program that it runs cleans up.
const NESTED: &str =
    r#"process.shell(ctx, '/bin/sh -c "$1" sh "$2"; true', {source, fifo}, options)"#;

const GRACEFUL: [(&str, &str); 6] = [
    ("nested shell", NESTED),
    ("shell", "process.shell(ctx, source, {fifo}, options)"),
    (
        "shell in a task",
        "task.scope(ctx, function() process.shell(ctx, source, {fifo}, options) end)",
    ),
    (
        "spawn",
        "task.scope(ctx, function(scope) process.spawn(ctx, scope, argv, options).wait() end)",
    ),
    (
        "pipeline",
        "task.scope(ctx, function(scope) process.pipeline(ctx, scope, {argv}, options).wait() end)",
    ),
    (
        "spawn_pty",
        "task.scope(ctx, function(scope) process.spawn_pty(ctx, scope, argv, options).wait() end)",
    ),
];

#[test]
fn a_grace_period_lets_children_clean_up_when_fino_ends() -> io::Result<()> {
    for (name, start) in GRACEFUL {
        for sent in [Signal::TERM, Signal::KILL] {
            let case = format!("{name} {sent:?}");
            let mut fixture = Fixture::new()?;
            let mut fino = fixture.command(&with_grace(start))?.spawn()?;
            fixture.wait_for(b"r");
            let started = Instant::now();
            signal(&fino, sent);
            fino.wait()?;
            assert!(started.elapsed() < Duration::from_secs(15), "{case}");
            // Nobody reads the output of a killed Fino, so head fails there.
            fixture.wait_for(b"c");
            fixture.assert_no_child_left(&case);
        }
    }
    Ok(())
}

#[test]
fn a_grace_period_applies_to_a_deadline_and_a_cancelled_scope() -> io::Result<()> {
    let nested = format!("options.timeout = 2\nassert(not pcall(function() {NESTED} end))");
    let nested_task = format!("task.scope(ctx, function()\n{nested}\nend)");
    for (name, start) in [
        ("nested timeout", nested.as_str()),
        ("nested timeout in a task", nested_task.as_str()),
        (
            "timeout",
            "options.timeout = 2\n\
             local ok, failure = pcall(process.shell, ctx, source, {fifo}, options)\n\
             assert(not ok and string.find(tostring(failure), \"timeout\", 1, true))",
        ),
        (
            "cancel",
            "task.scope(ctx, function(scope)\n\
             process.spawn(ctx, scope, argv, options)\n\
             scope.wait(2)\nscope.cancel()\nend)",
        ),
        (
            "cancel the scope of a call",
            "task.scope(ctx, function(scope)\n\
             scope.spawn(function() process.shell(ctx, source, {fifo}, options) end)\n\
             scope.wait(2)\nscope.cancel()\nend)",
        ),
        (
            "cancel the task of a call",
            "task.scope(ctx, function(scope)\n\
             local call = scope.spawn(function() process.shell(ctx, source, {fifo}, options) end)\n\
             scope.wait(2)\nassert(call.cancel())\nend)",
        ),
        (
            "cancel the task and the scope of a call",
            "task.scope(ctx, function(scope)\n\
             local call = scope.spawn(function() process.shell(ctx, source, {fifo}, options) end)\n\
             scope.wait(2)\nassert(call.cancel())\nscope.cancel()\nend)",
        ),
    ] {
        let mut fixture = Fixture::new()?;
        let started = Instant::now();
        let output = fixture.command(&with_grace(start))?.output()?;
        assert!(output.status.success(), "{name}: {output:?}");
        assert!(started.elapsed() < Duration::from_secs(15), "{name}");
        fixture.wait_for(b"rc");
        fixture.assert_no_child_left(name);
    }
    Ok(())
}

#[test]
fn a_pipeline_stage_can_finish_when_its_input_ends() -> io::Result<()> {
    // The first stage ends once its input does and its errors are read.
    let body = r#"local producer = [==[trap 'head -c 200000 /dev/zero >&2; cat; exit 0' TERM
echo line; while :; do sleep 0.05; done]==]
local consumer = [==[exec 3>"$1"; trap "" TERM; read line; printf r >&3
echo ready; cat; printf c >&3]==]
task.scope(ctx, function(scope)
    local pipeline = process.pipeline(ctx, scope, {
        {"/bin/sh", "-c", producer}, {"/bin/sh", "-c", consumer, "sh", fifo},
    }, {grace = 30})
    assert(pipeline.read_stdout() == "ready\n")
end)"#;
    let mut fixture = Fixture::new()?;
    let started = Instant::now();
    let output = fixture.command(body)?.output()?;
    assert!(output.status.success(), "{output:?}");
    assert!(started.elapsed() < Duration::from_secs(15));
    fixture.wait_for(b"rc");
    fixture.assert_no_child_left("pipeline");
    Ok(())
}

#[test]
fn a_pipeline_without_a_grace_period_does_not_end_its_input_first() -> io::Result<()> {
    let body = r#"local source = 'exec 3>"$1"; echo ready; cat; printf e >&3'
task.scope(ctx, function(scope)
    local pipeline = process.pipeline(ctx, scope, {
        {"/bin/sh", "-c", source, "sh", fifo}, {"cat"}, {"cat"}, {"cat"},
    })
    assert(pipeline.read_stdout() == "ready\n")
end)"#;
    let failed = r#"local source = 'exec 3>"$1"; read line; printf e >&3'
local stages = {{"cat"}, {"/bin/sh", "-c", source, "sh", fifo}, {"/nonexistent"}}
task.scope(ctx, function(scope)
    for _ = 1, 20 do
        assert(not pcall(process.pipeline, ctx, scope, stages))
    end
end)"#;
    for body in [body, failed] {
        let mut fixture = Fixture::new()?;
        let output = fixture.command(body)?.output()?;
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fixture.rest(), b"");
    }
    Ok(())
}

#[test]
fn a_child_that_ignores_sigterm_is_killed_after_the_grace_period() -> io::Result<()> {
    let source = "trap \\\"\\\" TERM; exec 3>$1; printf r >&3; while :; do sleep 0.1; done";
    let run = format!("process.shell(ctx, \"{source}\", {{fifo}}, {{timeout = 2, grace = 0.5}})");

    let mut fixture = Fixture::new()?;
    let body = format!("assert(not pcall(function() {run} end))");
    let started = Instant::now();
    let output = fixture.command(&body)?.output()?;
    assert!(output.status.success(), "{output:?}");
    assert!(started.elapsed() >= Duration::from_millis(2_500));
    fixture.wait_for(b"r");
    fixture.assert_no_child_left("deadline");

    // Three stages use the same period when the fourth cannot start.
    let stage = format!("{{\"/bin/sh\", \"-c\", \"{source}\", \"sh\", fifo}}");
    let body = format!(
        "task.scope(ctx, function(scope)\n\
         assert(not pcall(process.pipeline, ctx, scope, {{{stage}, {stage}, {stage}, \
         {{\"/nonexistent\"}}}}, {{grace = 4}}))\nend)"
    );
    let mut fixture = Fixture::new()?;
    let started = Instant::now();
    let output = fixture.command(&body)?.output()?;
    assert!(output.status.success(), "{output:?}");
    assert!(started.elapsed() < Duration::from_secs(8));
    fixture.assert_no_child_left("failed pipeline");

    // The guard keeps to the same period.
    let mut fixture = Fixture::new()?;
    let mut fino = fixture
        .command(&run.replace("timeout = 2, ", ""))?
        .spawn()?;
    fixture.wait_for(b"r");
    let started = Instant::now();
    signal(&fino, Signal::KILL);
    fino.wait()?;
    fixture.assert_no_child_left("guard");
    assert!(started.elapsed() >= Duration::from_millis(500));
    Ok(())
}

#[test]
fn an_invalid_grace_period_is_rejected() -> io::Result<()> {
    let fixture = Fixture::new()?;
    let body = r#"for _, grace in {0, -1, 0 / 0, 3601, "1"} :: {any} do
    local ok, failure = pcall(process.run, ctx, {"true"}, {grace = grace})
    assert(not ok and string.find(tostring(failure), "grace must be", 1, true), tostring(failure))
end"#;
    let output = fixture.command(body)?.output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(())
}

#[test]
fn a_second_sigterm_leaves_the_rest_of_the_grace_period() -> io::Result<()> {
    let source = r#"exec 3>"$1"; trap 'printf t >&3' TERM; printf r >&3
while :; do sleep 0.05; done"#;
    let mut fixture = Fixture::new()?;
    let mut fino = fixture
        .command(&format!(
            "process.shell(ctx, [==[{source}]==], {{fifo}}, {{grace = 4}})"
        ))?
        .spawn()?;
    fixture.wait_for(b"r");
    let started = Instant::now();
    signal(&fino, Signal::TERM);
    fixture.wait_for(b"t");
    thread::sleep(Duration::from_millis(2_000));
    signal(&fino, Signal::TERM);
    assert_eq!(fino.wait()?.code(), Some(143));
    assert!(started.elapsed() < Duration::from_millis(3_900));
    assert_eq!(fixture.rest(), b"", "SIGTERM came twice");
    assert!(started.elapsed() >= Duration::from_millis(3_900));
    assert!(started.elapsed() < Duration::from_millis(8_000));
    Ok(())
}

#[test]
fn a_terminal_with_a_grace_period_hangs_up_when_its_scope_ends() -> io::Result<()> {
    let mut fixture = Fixture::new()?;
    // The background program ends through the hangup. The handle stays in use.
    let body = r#"local source = 'exec 3>"$1"; /bin/sleep 60 & printf r >&3; exit 0'
local terminal
task.scope(ctx, function(scope)
    terminal = process.spawn_pty(ctx, scope, {"/bin/sh", "-c", source, "sh", fifo}, {grace = 5})
    terminal.wait()
end)
print("closed")
io.read_line(ctx)
print(terminal.pid)"#;
    let mut fino = fixture.command(body)?.stdin(Stdio::piped()).spawn()?;
    let mut line = String::new();
    BufReader::new(fino.stdout.take().unwrap()).read_line(&mut line)?;
    assert_eq!(line, "closed\n");
    fixture.wait_for(b"r");
    fixture.assert_no_child_left("terminal");
    drop(fino.stdin.take());
    fino.wait()?;
    Ok(())
}
