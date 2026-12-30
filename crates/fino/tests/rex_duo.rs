#![cfg(any(target_os = "macos", target_os = "linux"))]
//! The scripts of `examples/rex-duo` against a stand-in for the `rex` command.
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use tempfile::TempDir;

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/rex-duo")
}

/// A directory with the stand-in on its path, and the programs that run in it.
struct Desk {
    dir: TempDir,
    delay: &'static str,
}

impl Desk {
    fn new(delay: &'static str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in ["bin", "state", "work"] {
            fs::create_dir(dir.path().join(name)).unwrap();
        }
        fs::copy(example().join("stand-in/rex"), dir.path().join("bin/rex")).unwrap();
        fs::copy(example().join("rex.luau"), dir.path().join("work/rex.luau")).unwrap();
        Self { dir, delay }
    }

    fn program(&self, name: &str, body: &str) {
        let path = self.dir.path().join("bin").join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn fino(&self, args: &[&str]) -> Output {
        let bin = self.dir.path().join("bin");
        let path = format!("{}:{}", bin.display(), env::var("PATH").unwrap());
        Command::new(env!("CARGO_BIN_EXE_fino"))
            .args(args)
            .current_dir(self.dir.path().join("work"))
            .env("PATH", path)
            .env("REX_STAND_IN", self.dir.path().join("state"))
            .env("REX_STAND_IN_DELAY", self.delay)
            .output()
            .unwrap()
    }

    /// Run a script that has `session`, with `program` as its first block, and
    /// `follow`, which prints events until one has the given state.
    fn script(&self, body: &str) -> String {
        let source = format!(
            r#"--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local rex = require("./rex")
local ctx = host.arguments(...)
task.scope(ctx, function(scope)
    local session = rex.open(ctx, scope, {{command = {{"program"}}}})
    local function follow(state: string, seconds: number?)
        local last = session.wait(seconds or 20, function(event)
            print(event.block, event.state, event.kind or "", event.message or "", event.exit_code)
            return event.state == state
        end)
        if last == nil then
            print("time is up")
        end
    end
{body}
end)
"#
        );
        fs::write(self.dir.path().join("work/script.luau"), source).unwrap();
        let checked = self.fino(&["check", "script.luau"]);
        assert!(checked.status.success(), "{checked:?}");
        let output = self.fino(&["script.luau"]);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// Whether a process still follows this stand-in's events.
    fn listens(&self) -> bool {
        let output = Command::new("ps")
            .args(["-A", "-o", "args="])
            .output()
            .unwrap();
        let events = self.dir.path().join("state/events");
        String::from_utf8_lossy(&output.stdout).contains(events.to_str().unwrap())
    }
}

#[test]
fn the_scripts_pass_the_checker() {
    for file in ["rex.luau", "duo.luau"] {
        let output = Command::new(env!("CARGO_BIN_EXE_fino"))
            .args(["check", file])
            .current_dir(example())
            .output()
            .unwrap();
        assert!(output.status.success(), "{file}: {output:?}");
    }
}

#[test]
fn two_agents_work_side_by_side() {
    let desk = Desk::new("0");
    desk.program(
        "claude",
        r#"rex report working "" "Reading"
rex report blocked question "Which branch?"
rex report working
echo "one bug" >.duo/claude.md
rex report done
sleep 0.5
touch "$REX_STAND_IN/first"
sleep 1000 & echo $! >"$REX_STAND_IN/sleeper"; wait"#,
    );
    desk.program(
        "codex",
        r#"while [ ! -e "$REX_STAND_IN/first" ]; do sleep 0.05; done
exit 4"#,
    );
    let script = example().join("duo.luau");
    let work = desk.dir.path().join("work");
    let output = desk.fino(&[script.to_str().unwrap(), work.to_str().unwrap(), "60"]);
    let sleeper = fs::read_to_string(desk.dir.path().join("state/sleeper")).unwrap();
    Command::new("kill").arg(sleeper.trim()).status().unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    // The first answer can be ready before the script listens. It then shows
    // only where the agent stands now.
    let asked = "claude needs you: question Which branch?\n";
    assert_eq!(
        stdout.replace(asked, ""),
        "open in Rex: session:0001\nclaude: done\none bug\n\ncodex: exited, and it wrote no answer\n"
    );
    assert!(!desk.listens());
}

#[test]
fn each_report_arrives_once_and_in_order() {
    let desk = Desk::new("0");
    // Starts to report when the script has read the first look.
    desk.program(
        "program",
        r#"rex report idle
while [ ! -e go ]; do sleep 0.05; done
rex report working "" "Reading"
rex report blocked permission "Allow writing?"
rex report working "" "Reading"
rex report done "" "Finished"
exit 3"#,
    );
    let output = desk.script(
        r#"    local fs = require("@fino/fs")
    follow("idle")
    fs.write(ctx, "go", "")
    follow("exited")
    -- Long enough for another look at the current status.
    follow("nothing", 3)
    session.close()"#,
    );
    assert_eq!(
        output,
        "block:0001\tidle\t\t\tnil\n\
         block:0001\tworking\t\tReading\tnil\n\
         block:0001\tblocked\tpermission\tAllow writing?\tnil\n\
         block:0001\tworking\t\tReading\tnil\n\
         block:0001\tdone\t\tFinished\tnil\n\
         block:0001\texited\t\t\t3\n\
         time is up\n"
    );
    let killed = fs::read_to_string(desk.dir.path().join("state/killed")).unwrap();
    assert_eq!(killed, "session:0001\n");
    assert!(!desk.listens());
}

/// The listener starts too late for all of these reports.
#[test]
fn a_report_from_before_the_listener_is_found() {
    let desk = Desk::new("1000");
    desk.program(
        "program",
        r#"rex report working
rex report done "" "Early"
while [ ! -e go ]; do sleep 0.05; done"#,
    );
    desk.program("other", "sleep 0.1");
    let output = desk.script(
        r#"    local fs = require("@fino/fs")
    follow("done")
    fs.write(ctx, "go", "")
    follow("exited")
    session.detach()"#,
    );
    let output = output.replace("block:0001\tworking\t\t\tnil\n", "");
    assert_eq!(
        output,
        "block:0001\tdone\t\tEarly\tnil\nblock:0001\texited\t\t\tnil\n"
    );
}

#[test]
fn a_second_program_has_its_own_block_and_screen() {
    let desk = Desk::new("0");
    desk.program("program", "sleep 0.1; rex report done; sleep 3");
    desk.program("other", "echo hello; rex report blocked auth; sleep 3");
    let output = desk.script(
        r#"    local other = session.split({command = {"other"}, direction = "below"})
    print(session.first, other)
    local event = session.wait(20, function(event) return event.block == other end)
    print(if event then `{event.block} {event.state} {event.kind}` else "none")
    print(session.capture(other))
    print(session.wait(0, function() return false end))
    session.detach()"#,
    );
    assert_eq!(
        output,
        "block:0001\tblock:0002\nblock:0002 blocked auth\nhello\nnil\n"
    );
}

#[test]
fn a_missing_rex_is_named() {
    let desk = Desk::new("0");
    desk.program("program", "exit 0");
    fs::remove_file(desk.dir.path().join("bin/rex")).unwrap();
    let work = desk.dir.path().join("work");
    let script = example().join("duo.luau");
    let output = desk.fino(&[script.to_str().unwrap(), work.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains(r#"spawn: "rex": No such file or directory"#),
        "{stderr}"
    );
}
