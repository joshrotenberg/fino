#![cfg(unix)]

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use serde_json::{Value, json};

#[path = "support/relocation.rs"]
mod relocation;

const WAIT: Duration = Duration::from_secs(15);

fn fino() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_fino"))
}

struct Client {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<Value>,
    sequence: u64,
    events: Vec<Value>,
}

impl Client {
    fn start(fino: &Path, directory: &Path) -> Self {
        let mut child = Command::new(fino)
            .args(["debug", "--stdio"])
            .current_dir(directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let (send, output) = mpsc::sync_channel(32);
        thread::spawn(move || {
            let mut line = String::new();
            while stdout.read_line(&mut line).unwrap() > 0 {
                let length: usize = line
                    .strip_prefix("Content-Length: ")
                    .unwrap()
                    .trim()
                    .parse()
                    .unwrap();
                line.clear();
                stdout.read_line(&mut line).unwrap();
                assert_eq!(line, "\r\n");
                line.clear();
                let mut body = vec![0; length];
                stdout.read_exact(&mut body).unwrap();
                if send.send(serde_json::from_slice(&body).unwrap()).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            input,
            output,
            sequence: 0,
            events: Vec::new(),
        }
    }

    fn next(&self) -> Value {
        self.output
            .recv_timeout(WAIT)
            .expect("debug adapter response or event")
    }

    fn request(&mut self, command: &str, arguments: Value) -> Value {
        self.sequence += 1;
        let body = serde_json::to_vec(&json!({
            "type": "request", "seq": self.sequence, "command": command, "arguments": arguments,
        }))
        .unwrap();
        let input = self.input.as_mut().unwrap();
        write!(input, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
        input.write_all(&body).unwrap();
        input.flush().unwrap();
        loop {
            let message = self.next();
            if message["type"] == "event" {
                self.events.push(message);
            } else {
                assert_eq!(message["request_seq"], self.sequence, "{message}");
                assert_eq!(message["success"], true, "{message}");
                return message["body"].clone();
            }
        }
    }

    fn next_event(&mut self, name: &str) -> Value {
        let message = if self.events.is_empty() {
            self.next()
        } else {
            self.events.remove(0)
        };
        assert_eq!(message["type"], "event", "{message}");
        assert_eq!(message["event"], name, "{message}");
        message["body"].clone()
    }

    fn event(&mut self, name: &str) -> Value {
        if let Some(index) = self.events.iter().position(|event| event["event"] == name) {
            return self.events.remove(index)["body"].clone();
        }
        loop {
            let message = self.next();
            assert_eq!(message["type"], "event", "{message}");
            if message["event"] == name {
                return message["body"].clone();
            }
            self.events.push(message);
        }
    }

    fn initialize(&mut self) {
        let capabilities = self.request("initialize", json!({"adapterID": "fino"}));
        assert_eq!(capabilities["supportsConfigurationDoneRequest"], true);
        self.event("initialized");
    }

    fn close(mut self) {
        self.input.take();
        assert_eq!(
            self.output.recv_timeout(WAIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn assert_skip(notice: Value, path: &Path, line: u32, reason: &str) {
    assert_eq!(notice["category"], "console", "{notice}");
    assert_eq!(notice["source"]["path"], path.to_str().unwrap());
    assert_eq!(notice["line"], line);
    assert!(
        notice["output"].as_str().unwrap().contains(reason),
        "{notice}"
    );
}

#[test]
fn relocated_runner_debugs_the_original_reference_project() {
    let install = tempfile::tempdir().unwrap();
    let runner = install.path().join("fino");
    relocation::copy_runner(&runner).unwrap();
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/reference-project");
    fs::create_dir(root.join("src")).unwrap();
    for file in ["main.luau", "src/lines.luau", "sample.txt"] {
        fs::copy(example.join(file), root.join(file)).unwrap();
    }
    let ordinary = Command::new(&runner)
        .current_dir(&root)
        .arg("main.luau")
        .output()
        .unwrap();
    assert!(ordinary.status.success());
    assert_eq!(ordinary.stdout, b"sample.txt: 2 lines\n");
    assert!(ordinary.stderr.is_empty());

    let mut client = Client::start(&runner, install.path());
    client.initialize();
    client.request(
        "launch",
        json!({"program": "main.luau", "cwd": root, "args": ["sample.txt"]}),
    );
    let source = root.join("src/lines.luau");
    let pending = client.request(
        "setBreakpoints",
        json!({
            "source": {"path": source}, "breakpoints": [{"line": 1}, {"line": 11}, {"line": 5}],
        }),
    );
    client.request("configurationDone", json!({}));
    for (index, actual) in [3, 11, 5].into_iter().enumerate() {
        let pending = &pending["breakpoints"][index];
        assert_eq!(pending["verified"], false);
        let installed = client.event("breakpoint");
        assert_eq!(installed["breakpoint"]["verified"], true);
        assert_eq!(installed["breakpoint"]["line"], actual);
        assert_eq!(installed["breakpoint"]["id"], pending["id"]);
    }
    for line in [3, 11] {
        assert_skip(client.event("output"), &source, line, "cannot yield");
    }
    let stopped = client.event("stopped");
    assert_eq!(stopped["reason"], "breakpoint");
    assert!(!client.events.iter().any(|event| event["event"] == "output"));

    let thread = &stopped["threadId"];
    let stack = client.request("stackTrace", json!({"threadId": thread}));
    let frame = &stack["stackFrames"][0];
    assert_eq!(frame["source"]["path"], source.to_str().unwrap());
    assert_eq!(frame["line"], 5);
    let scopes = client.request("scopes", json!({"frameId": frame["id"]}));
    let variables = client.request(
        "variables",
        json!({
            "variablesReference": scopes["scopes"][0]["variablesReference"],
        }),
    );
    assert!(
        variables["variables"]
            .as_array()
            .unwrap()
            .iter()
            .any(|local| {
                local["name"] == "breaks" && local["type"] == "number" && local["value"] == "2"
            })
    );
    client.request("continue", json!({"threadId": thread}));
    assert_eq!(
        client.event("output")["output"]
            .as_str()
            .unwrap()
            .as_bytes(),
        ordinary.stdout
    );
    assert_eq!(client.event("exited")["exitCode"], 0);
    client.event("terminated");
    client.request("disconnect", json!({}));
    client.close();
}

#[test]
fn skipped_callbacks_keep_the_breakpoint_for_later_yieldable_calls() {
    let project = tempfile::tempdir().unwrap();
    let source = project
        .path()
        .canonicalize()
        .unwrap()
        .join("callbacks.luau");
    fs::write(
        &source,
        r#"-- fino: script
local ctx = ...
local task = require("@fino/task")
local function less(a, b)
    return a < b
end
table.sort({4, 3, 2, 1}, less)
task.scope(ctx, function(scope)
    scope.spawn(function()
        print("spawn")
    end)
end)
assert(pcall(function()
    return less(1, 2)
end))
assert(less(1, 2))
print("done")
"#,
    )
    .unwrap();

    let mut client = Client::start(fino(), project.path());
    client.initialize();
    client.request("launch", json!({"program": source}));
    client.request(
        "setBreakpoints",
        json!({
            "source": {"path": source}, "breakpoints": [{"line": 5}, {"line": 10}],
        }),
    );
    client.request("configurationDone", json!({}));
    for line in [5, 10] {
        let installed = client.next_event("breakpoint");
        assert_eq!(installed["breakpoint"]["line"], line);
    }
    // The VM records both notices without touching the DAP output pipe. The
    // target can print before the adapter flushes them at its next real stop.
    assert_eq!(client.next_event("output")["output"], "spawn\n");
    assert_skip(client.next_event("output"), &source, 5, "cannot yield");
    assert_skip(
        client.next_event("output"),
        &source,
        10,
        "outside the debugged entry coroutine",
    );
    for _ in 0..2 {
        let stopped = client.next_event("stopped");
        let thread = &stopped["threadId"];
        let stack = client.request("stackTrace", json!({"threadId": thread}));
        assert_eq!(stack["stackFrames"][0]["line"], 5);
        client.request("continue", json!({"threadId": thread}));
        client.next_event("continued");
    }
    assert_eq!(client.next_event("output")["output"], "done\n");
    assert_eq!(client.next_event("exited")["exitCode"], 0);
    client.next_event("terminated");
    assert!(
        !client
            .events
            .iter()
            .any(|event| matches!(event["event"].as_str(), Some("output" | "stopped")))
    );
    client.request("disconnect", json!({}));
    client.close();
}

#[test]
fn repeatedly_compiled_imports_bound_notices_and_keep_valid_stops() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    let module = root.join("failing.luau");
    let source = root.join("main.luau");
    fs::write(&module, "error('retry')\n").unwrap();
    fs::write(
        &source,
        r#"-- fino: script
local function retry(n)
    for _ = 1, n do
        assert(not pcall(require, "./failing"))
    end
end
retry(150)
retry(3)
print("done")
"#,
    )
    .unwrap();

    let mut client = Client::start(fino(), &root);
    client.initialize();
    client.request("launch", json!({"program": source}));
    for (path, line) in [(&module, 1), (&source, 8)] {
        client.request(
            "setBreakpoints",
            json!({
                "source": {"path": path}, "breakpoints": [{"line": line}],
            }),
        );
    }
    client.request("configurationDone", json!({}));
    let stopped = client.event("stopped");
    let stack = client.request("stackTrace", json!({"threadId": stopped["threadId"]}));
    assert_eq!(stack["stackFrames"][0]["line"], 8);
    for _ in 0..128 {
        assert_skip(client.event("output"), &module, 1, "cannot yield");
    }
    let limit = client.event("output");
    assert_eq!(limit["category"], "console");
    assert!(limit["output"].as_str().unwrap().contains("suppressed"));
    client.request("continue", json!({"threadId": stopped["threadId"]}));
    assert_eq!(client.event("output")["output"], "done\n");
    assert_eq!(client.event("exited")["exitCode"], 0);
    client.event("terminated");
    assert!(!client.events.iter().any(|event| event["event"] == "output"));
    client.request("disconnect", json!({}));
    client.close();
}

#[test]
fn the_same_breakpoint_can_stop_again_after_continue() {
    let project = tempfile::tempdir().unwrap();
    let source = project.path().join("loop.luau");
    fs::write(
        &source,
        "-- fino: script\nfor index = 1, 2 do\n    print(index)\nend\n",
    )
    .unwrap();
    let mut client = Client::start(fino(), project.path());
    client.initialize();
    client.request(
        "setBreakpoints",
        json!({"source": {"path": source}, "breakpoints": [{"line": 3}]}),
    );
    client.request("configurationDone", json!({}));
    client.request("launch", json!({"program": source}));
    for expected in ["1\n", "2\n"] {
        let stopped = client.event("stopped");
        client.request("continue", json!({"threadId": stopped["threadId"]}));
        assert_eq!(client.event("output")["output"], expected);
    }
    assert_eq!(client.event("exited")["exitCode"], 0);
    client.event("terminated");
    client.request("disconnect", json!({}));
    client.close();
}

#[test]
fn a_breakpoint_in_a_taro_file_stops_on_its_line() {
    let project = tempfile::tempdir().unwrap();
    let source = project.path().canonicalize().unwrap().join("area.taro");
    fs::write(
        &source,
        "#!/usr/bin/env fino\n; a comment\n(fn area [w: number\n          h: number]\n  (local both (* w h))\n  \
         (print\n    both))\n(area 2 3)\n",
    )
    .unwrap();
    let mut client = Client::start(fino(), project.path());
    client.initialize();
    client.request("launch", json!({"program": source}));
    client.request(
        "setBreakpoints",
        json!({"source": {"path": source}, "breakpoints": [{"line": 6}]}),
    );
    client.request("configurationDone", json!({}));
    let stopped = client.event("stopped");
    let thread = &stopped["threadId"];
    let trace = client.request("stackTrace", json!({"threadId": thread}));
    let frames = trace["stackFrames"].as_array().unwrap();
    let lines: Vec<_> = frames.iter().map(|frame| &frame["line"]).collect();
    assert_eq!(lines, [6, 8], "{trace}");
    assert_eq!(frames[0]["name"], "area");
    client.request("continue", json!({"threadId": thread}));
    assert_eq!(client.event("output")["output"], "6\n");
    assert_eq!(client.event("exited")["exitCode"], 0);
    client.event("terminated");
    client.request("disconnect", json!({}));
    client.close();
}

#[test]
fn a_script_exit_reports_its_status_and_message() {
    let project = tempfile::tempdir().unwrap();
    let source = project.path().join("exit.luau");
    fs::write(
        &source,
        "-- fino: script\nlocal ctx = ...\nlocal process = require('@fino/process')\nprocess.exit(ctx, 3, 'stop')\n",
    )
    .unwrap();
    // The exit comes before and after the first stop.
    for lines in [&[][..], &[4]] {
        let mut client = Client::start(fino(), project.path());
        client.initialize();
        let breakpoints: Vec<_> = lines.iter().map(|line| json!({"line": line})).collect();
        client.request(
            "setBreakpoints",
            json!({"source": {"path": source}, "breakpoints": breakpoints}),
        );
        client.request("launch", json!({"program": source}));
        client.request("configurationDone", json!({}));
        if !lines.is_empty() {
            let stopped = client.event("stopped");
            client.request("continue", json!({"threadId": stopped["threadId"]}));
        }
        let output = client.event("output");
        assert_eq!(output["category"], "stderr");
        assert_eq!(output["output"], "stop\n");
        assert_eq!(client.event("exited")["exitCode"], 3);
        client.event("terminated");
        client.close();
    }
}

#[test]
fn an_unmarked_script_receives_its_arguments_and_ends_the_session() {
    let project = tempfile::tempdir().unwrap();
    fs::write(
        project.path().join("plain.luau"),
        "local ctx, argv = ...\nprint(type(ctx), argv[1])",
    )
    .unwrap();
    let mut client = Client::start(fino(), project.path());
    client.initialize();
    client.request("launch", json!({"program": "plain.luau", "args": ["tea"]}));
    client.request("configurationDone", json!({}));
    assert_eq!(client.event("output")["output"], "table\ttea\n");
    assert_eq!(client.event("exited")["exitCode"], 0);
    client.event("terminated");
    client.request("disconnect", json!({}));
    client.close();
}

#[test]
fn closing_the_command_pipe_interrupts_running_luau() {
    let project = tempfile::tempdir().unwrap();
    let source = project.path().join("loop.luau");
    fs::write(
        &source,
        "-- fino: script\nlocal ctx = ...\nassert(ctx.io.read_line() == nil)\nprint('running')\nwhile true do end\n",
    )
    .unwrap();
    let mut client = Client::start(fino(), project.path());
    client.initialize();
    client.request("launch", json!({"program": source}));
    client.request("configurationDone", json!({}));
    assert_eq!(client.event("output")["output"], "running\n");
    for _ in 0..20 {
        let threads = client.request("threads", json!({}));
        assert_eq!(threads["threads"][0]["name"], "main");
    }
    client.input.take();
    assert_eq!(client.event("exited")["exitCode"], 1);
    client.event("terminated");
    client.close();
}

#[test]
fn an_uncaught_table_reports_its_message_and_the_line_that_raised_it() {
    let project = tempfile::tempdir().unwrap();
    let source = project.path().join("refuse.luau");
    let value = "setmetatable({}, {__tostring = function() return 'refused' end})";
    for (first, call, continues) in [
        (
            "-- fino: script",
            "task.with_timeout(ctx, 60, refuse)",
            false,
        ),
        ("-- no marker", "task.with_timeout(ctx, 60, refuse)", false),
        (
            "-- fino: script",
            "task.scope(ctx, function() task.with_timeout(ctx, 60, refuse) end)",
            true,
        ),
        ("-- fino: script", "refuse()", true),
    ] {
        fs::write(
            &source,
            format!(
                "{first}\n\
                 local task = require('@fino/task')\n\
                 local ctx = ...\n\
                 local function refuse()\n\
                 error({value})\n\
                 end\n\
                 {call}\n"
            ),
        )
        .unwrap();
        let mut client = Client::start(fino(), project.path());
        client.initialize();
        if continues {
            client.request(
                "setBreakpoints",
                json!({"source": {"path": source}, "breakpoints": [{"line": 7}]}),
            );
        }
        client.request("configurationDone", json!({}));
        client.request("launch", json!({"program": source}));
        if continues {
            let stopped = client.event("stopped");
            client.request("continue", json!({"threadId": stopped["threadId"]}));
        }
        let output = client.event("output");
        assert_eq!(output["category"], "stderr", "{output}");
        let text = output["output"].as_str().unwrap();
        assert!(
            text.starts_with("runtime error: refused\nstack traceback:\n"),
            "{text}"
        );
        for line in ["refuse.luau:5: in function", "refuse.luau:7: in function"] {
            assert!(text.contains(line), "{call}: {line:?} in\n{text}");
        }
        assert_eq!(client.event("exited")["exitCode"], 1);
        client.event("terminated");
        client.request("disconnect", json!({}));
        client.close();
    }
}
