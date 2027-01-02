#![cfg(any(target_os = "macos", target_os = "linux"))]
//! The scripts of `examples/rex-duo` against a stand-in for the `rex` command.
use std::{
    env, fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output},
};

use tempfile::TempDir;

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/rex-duo")
}

/// The tools that the stand-in and the test programs call.
const TOOLS: [&str; 7] = ["cat", "mv", "rm", "sleep", "tail", "touch", "wc"];

/// A tool of the system, never one of the caller's `PATH`.
fn system(tool: &str) -> PathBuf {
    ["/usr/bin", "/bin"]
        .iter()
        .map(|folder| Path::new(folder).join(tool))
        .find(|path| {
            fs::metadata(path)
                .is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
        })
        .unwrap_or_else(|| panic!("{tool} is not in /usr/bin or /bin"))
}

/// A directory with the stand-in and the programs that run in it. Its `bin` is
/// their whole path, so no `rex`, `claude` or `codex` of the machine is on it.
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
        for tool in TOOLS {
            symlink(system(tool), dir.path().join("bin").join(tool)).unwrap();
        }
        Self { dir, delay }
    }

    fn bin(&self) -> PathBuf {
        self.dir.path().join("bin")
    }

    /// Run `body` before the stand-in at each call.
    fn before_rex(&self, body: &str) {
        let bin = self.dir.path().join("bin");
        fs::rename(bin.join("rex"), bin.join("stand-in")).unwrap();
        self.program("rex", &format!("{body}\nexec stand-in \"$@\""));
    }

    fn program(&self, name: &str, body: &str) {
        let path = self.dir.path().join("bin").join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn fino(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_fino"))
            .args(args)
            .current_dir(self.dir.path().join("work"))
            .env("PATH", self.bin())
            .env("REX_STAND_IN", self.dir.path().join("state"))
            .env("REX_STAND_IN_DELAY", self.delay)
            .output()
            .unwrap()
    }

    /// Run a script that has `session`, with `program` as its first block, and
    /// `follow`, which prints events until one has the given state.
    fn script(&self, body: &str) -> String {
        let output = self.attempt(body);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn attempt(&self, body: &str) -> Output {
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
        self.fino(&["script.luau"])
    }

    /// Whether a process still follows this stand-in's events.
    fn listens(&self) -> bool {
        let output = Command::new(system("ps"))
            .args(["-A", "-o", "args="])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let events = self.dir.path().join("state/events");
        String::from_utf8_lossy(&output.stdout).contains(events.to_str().unwrap())
    }
}

#[test]
fn the_scripts_pass_the_checker() {
    let desk = Desk::new("0");
    for file in ["rex.luau", "duo.luau"] {
        let output = Command::new(env!("CARGO_BIN_EXE_fino"))
            .args(["check", file])
            .current_dir(example())
            .env("PATH", desk.bin())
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
        r#"while [ ! -e "$REX_STAND_IN/listening" ]; do sleep 0.05; done
rex report working "" "Reading"
rex report blocked question "Which branch?"
rex report working
echo "$1" >.duo/claude-review.md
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
    let (script, work) = (script.to_str().unwrap(), work.to_str().unwrap());
    let output = desk.fino(&[script, work, "the last commit", "60"]);
    let sleeper = fs::read_to_string(desk.dir.path().join("state/sleeper")).unwrap();
    Command::new(system("kill"))
        .arg(sleeper.trim())
        .status()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    // A look can overtake the events on a slow machine. The script then sees
    // only where the agent stands now.
    let asked = "claude needs you: question Which branch?\n";
    assert_eq!(
        stdout.replace(asked, ""),
        "open in Rex: session:0001\nclaude: done\nReview the last commit for correctness. Do not \
         change any code. Write your findings to .duo/claude-review.md.\n\n\
         codex: exited, and it wrote no answer\n"
    );
    assert!(!desk.listens());
}

/// An agent at its usage limit reports an error, and can go on later.
#[test]
fn an_agent_that_stops_without_an_answer_can_go_on() {
    let desk = Desk::new("0");
    desk.program(
        "claude",
        r#"while [ ! -e "$REX_STAND_IN/listening" ]; do sleep 0.05; done
rex report idle
rex report working
rex report error "" "Limit reached"
sleep 3
rex report working
rex report done
rex report idle
sleep 3
rex report working
echo "one bug" >.duo/claude-review.md
rex report blocked permission "Run it?"
sleep 3
rex report idle
sleep 3"#,
    );
    desk.program("codex", "exit 4");
    let script = example().join("duo.luau");
    let work = desk.dir.path().join("work");
    let (script, work) = (script.to_str().unwrap(), work.to_str().unwrap());
    let output = desk.fino(&[script, work, "the last commit", "60"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        stdout.replace("codex: exited, and it wrote no answer\n", ""),
        "open in Rex: session:0001\nclaude: error, and not finished: Limit reached\n\
         claude: done, and not finished\n\
         claude needs you: permission Run it?\nclaude: idle\none bug\n\n"
    );
}

#[test]
fn an_unfinished_answer_is_shown_when_the_time_is_up() {
    let desk = Desk::new("0");
    desk.program(
        "claude",
        r#"rex report working
echo "half" >.duo/claude-review.md
sleep 6"#,
    );
    desk.program("codex", "sleep 6");
    let script = example().join("duo.luau");
    let work = desk.dir.path().join("work");
    let (script, work) = (script.to_str().unwrap(), work.to_str().unwrap());
    let output = desk.fino(&[script, work, "the last commit", "2"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let claude = "claude: not finished in 2 seconds. Its answer so far:\nhalf\n\n";
    assert!(stdout.contains(claude), "{stdout}");
    assert!(
        stdout.contains("codex: no answer in 2 seconds\n"),
        "{stdout}"
    );
}

#[test]
fn a_run_without_something_to_review_is_refused() {
    let desk = Desk::new("0");
    let script = example().join("duo.luau");
    for more in [&[][..], &[""][..]] {
        let output = desk.fino(&[&[script.to_str().unwrap(), "."][..], more].concat());
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("usage: fino duo.luau"), "{stderr}");
    }
}

#[test]
fn each_report_arrives_once_and_in_order() {
    let desk = Desk::new("0");
    // Starts to report when the script has read the first look.
    desk.program(
        "program",
        r#"rex report idle
while [ ! -e go ] || [ ! -e "$REX_STAND_IN/listening" ]; do sleep 0.05; done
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

/// A look blocks the script, so the events of that time are read after it.
#[test]
fn slow_commands_do_not_reorder_reports() {
    let desk = Desk::new("0");
    desk.before_rex(r#"[ "$1" != block ] || sleep 0.7"#);
    desk.program(
        "program",
        r#"rex report idle
while [ ! -e go ] || [ ! -e "$REX_STAND_IN/listening" ]; do sleep 0.05; done
for i in 1 2 3; do
rex report working "" "$i"
rex report blocked question "$i"
sleep 1
done
exit 3"#,
    );
    let output = desk.script(
        r#"    local fs = require("@fino/fs")
    follow("idle")
    fs.write(ctx, "go", "")
    follow("exited", 60)
    session.close()"#,
    );
    assert_eq!(
        output,
        "block:0001\tidle\t\t\tnil\n\
         block:0001\tworking\t\t1\tnil\n\
         block:0001\tblocked\tquestion\t1\tnil\n\
         block:0001\tworking\t\t2\tnil\n\
         block:0001\tblocked\tquestion\t2\tnil\n\
         block:0001\tworking\t\t3\tnil\n\
         block:0001\tblocked\tquestion\t3\tnil\n\
         block:0001\texited\t\t\t3\n"
    );
}

/// One look asks for the status of each block, and the events of both arrive
/// in the meantime.
#[test]
fn slow_commands_lose_no_report_of_a_second_block() {
    let desk = Desk::new("0");
    desk.before_rex(r#"[ "$1" != block ] || sleep 0.6"#);
    for name in ["program", "other"] {
        desk.program(
            name,
            r#"while [ ! -e "$REX_STAND_IN/listening" ]; do sleep 0.05; done
for i in 1 2 3 4 5 6 7 8; do
rex report working "" "$i"
rex report blocked question "$i"
sleep 0.4
done
exit 3"#,
        );
    }
    let output = desk.script(
        r#"    local other = session.split({command = {"other"}})
    local seen: {[string]: {string}} = {[session.first] = {}, [other] = {}}
    local ended = 0
    session.wait(60, function(event)
        table.insert(seen[event.block], `{event.message or event.exit_code}`)
        ended += if event.state == "exited" then 1 else 0
        return ended == 2
    end)
    print(table.concat(seen[session.first], " "))
    print(table.concat(seen[other], " "))
    session.close()"#,
    );
    let expected = "1 1 2 2 3 3 4 4 5 5 6 6 7 7 8 8 3\n";
    assert_eq!(output, expected.repeat(2));
}

/// Two other tasks leave the script no idle moment.
#[test]
fn busy_tasks_lose_no_report() {
    let desk = Desk::new("0");
    desk.before_rex(r#"[ "$1" != block ] || sleep 0.3"#);
    desk.program(
        "program",
        r#"while [ ! -e "$REX_STAND_IN/listening" ]; do sleep 0.05; done
i=0
while [ $i -lt 40 ]; do
i=$((i + 1))
rex report working "" "$i"
sleep 0.1
done
exit 3"#,
    );
    let output = desk.script(
        r#"    local process = require("@fino/process")
    local busy = {}
    for index = 1, 2 do
        busy[index] = scope.spawn(function()
            while true do
                scope.wait(0.1)
                process.run(ctx, {"sleep", "0.4"})
            end
        end)
    end
    local count = 0
    session.wait(60, function(event)
        count += 1
        return event.state == "exited"
    end)
    print(count)
    for _, handle in busy do
        handle.cancel()
    end
    session.close()"#,
    );
    assert_eq!(output, "41\n");
}

/// The exit arrives as an event before the grace for the report is over.
#[test]
fn a_report_that_a_look_found_comes_before_the_exit() {
    let desk = Desk::new("0");
    // The look comes after the report, and the listener after the look.
    desk.before_rex(
        r#"case "$1 ${7:-}" in
new*)
    stand-in "$@"
    while [ ! -e "$REX_STAND_IN/reported" ]; do sleep 0.01; done
    exit ;;
events*) while [ ! -e "$REX_STAND_IN/looked" ]; do sleep 0.01; done ;;
*program_status) stand-in "$@"; status=$?; touch "$REX_STAND_IN/looked"; exit $status ;;
esac"#,
    );
    desk.program(
        "program",
        r#"rex report done "" "Early"
touch "$REX_STAND_IN/reported"
while [ ! -e "$REX_STAND_IN/listening" ]; do sleep 0.01; done
exit 4"#,
    );
    let output = desk.script("    session.wait(0, function() return false end)\n    follow(\"exited\")\n    session.detach()");
    assert_eq!(
        output,
        "block:0001\tdone\t\tEarly\tnil\nblock:0001\texited\t\t\t4\n"
    );
}

/// The script does other work between calls that do not wait.
#[test]
fn a_wait_of_zero_seconds_reads_the_events() {
    let desk = Desk::new("0");
    desk.program(
        "program",
        r#"while [ ! -e "$REX_STAND_IN/listening" ]; do sleep 0.05; done
sleep 0.5
rex report working
rex report blocked question "Which?"
rex report working
rex report done
exit 3"#,
    );
    let output = desk.script(
        r#"    local process = require("@fino/process")
    local ended = false
    while not ended do
        session.wait(0, function(event)
            print(event.state, event.exit_code)
            ended = event.state == "exited"
            return false
        end)
        process.run(ctx, {"sleep", "0.7"})
    end
    session.detach()"#,
    );
    assert_eq!(
        output,
        "working\tnil\nblocked\tnil\nworking\tnil\ndone\tnil\nexited\t3\n"
    );
}

#[test]
fn a_listener_that_fails_is_an_error() {
    let desk = Desk::new("0");
    desk.before_rex(r#"[ "$1" != events ] || { echo "Error: no server" >&2; exit 4; }"#);
    desk.program("program", "sleep 5");
    let output = desk.attempt("    follow(\"exited\")");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("rex events ended with status 4: Error: no server"),
        "{stderr}"
    );
}

/// The answer of Rex 1.0.1 to `rex block call program_status`.
#[test]
fn the_answer_of_rex_is_read() {
    let desk = Desk::new("0");
    desk.before_rex(
        r#"[ "${7:-}" != program_status ] || { cat <<'END'
{
  "records": [
    {
      "state": "done",
      "app": "example",
      "effective_app": "example",
      "msg": "hello",
      "updated_at": "2026-01-01T09:30:00.123456-08:00",
      "owner": {
        "pid": 1,
        "name": "sh"
      }
    }
  ]
}
END
exit; }"#,
    );
    desk.program("program", "sleep 5");
    let output = desk.script(
        r#"    local event = session.wait(20, function(event)
        return event.state == "done"
    end)
    assert(event ~= nil)
    print(event.block, event.state, event.kind, event.message, event.app)
    session.close()"#,
    );
    assert_eq!(output, "block:0001\tdone\tnil\thello\texample\n");
}

#[test]
fn an_unknown_answer_is_an_error() {
    for answer in ["null", "", r#"{"status":[]}"#, r#"{"records":[{"id":""}]}"#] {
        let desk = Desk::new("0");
        desk.before_rex(&format!(
            r#"[ "${{7:-}}" != program_status ] || {{ echo '{answer}'; exit; }}"#
        ));
        desk.program("program", "sleep 5");
        let output = desk.attempt("    follow(\"exited\")");
        assert_eq!(output.status.code(), Some(1), "{answer}: {output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        let known = ["gave no records", "gave a status without a state"];
        assert!(known.iter().any(|text| stderr.contains(text)), "{stderr}");
    }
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
    let (script, work) = (script.to_str().unwrap(), work.to_str().unwrap());
    let output = desk.fino(&[script, work, "the last commit"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains(r#"spawn: "rex": No such file or directory"#),
        "{stderr}"
    );
}
