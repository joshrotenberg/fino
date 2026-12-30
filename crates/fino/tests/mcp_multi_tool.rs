#![cfg(all(feature = "mcp", unix))]

use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

const FINO: &str = env!("CARGO_BIN_EXE_fino");
const IO_TIMEOUT: Duration = Duration::from_secs(5);

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/mcp-multi-tool")
        .join(name)
}

fn lines(reader: impl Read + Send + 'static) -> Receiver<String> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    receive
}

struct Server {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<String>,
    stderr: Receiver<String>,
}

impl Server {
    fn start(command: &mut Command) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        Ok(Self {
            input: child.stdin.take(),
            output: lines(child.stdout.take().unwrap()),
            stderr: lines(child.stderr.take().unwrap()),
            child,
        })
    }

    fn send(&mut self, message: Value) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{message}").unwrap();
        input.flush().unwrap();
    }

    fn receive(&self, limit: Duration) -> Value {
        let line = self.output.recv_timeout(limit).expect("MCP response");
        serde_json::from_str(&line).unwrap()
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params}));
        let response = self.receive(IO_TIMEOUT);
        assert_eq!(response["id"], id, "{response}");
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }

    fn initialize(&mut self) {
        let result = self.request(
            1,
            "initialize",
            json!({
                "protocolVersion":"2025-06-18", "capabilities":{},
                "clientInfo":{"name":"fino-fixture","version":"1"}
            }),
        );
        assert_eq!(result["serverInfo"]["name"], "fino");
        self.send(json!({"jsonrpc":"2.0", "method":"notifications/initialized"}));
    }

    fn start_busy_call(&mut self, id: u64, replace_error: bool) {
        self.send(json!({
            "jsonrpc":"2.0", "id":id, "method":"tools/call",
            "params":{"name":"slow", "arguments":{"busy":true,"replace_error":replace_error}}
        }));
        assert_eq!(
            self.stderr
                .recv_timeout(IO_TIMEOUT)
                .expect("busy tool started"),
            "slow tool started"
        );
    }

    fn stop(&mut self) -> io::Result<()> {
        self.stop_within(IO_TIMEOUT)
    }

    fn stop_within(&mut self, limit: Duration) -> io::Result<()> {
        self.input.take();
        let end = Instant::now() + limit;
        loop {
            if let Some(status) = self.child.try_wait()? {
                assert!(status.success(), "{status}");
                return Ok(());
            }
            assert!(Instant::now() < end, "server did not stop");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn stdio_deadline_and_peer_cancellation_leave_siblings_and_later_calls_healthy() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let mut server = Server::start(
        Command::new(FINO)
            .args(["--mcp", "mcp", "serve", "--root"])
            .arg(root.path())
            .arg(fixture("slow.luau"))
            .arg(fixture("echo.luau")),
    )?;
    server.initialize();
    let result = server.request(2, "tools/list", json!({}));
    let mut names: Vec<_> = result["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["echo", "slow"]);

    server.start_busy_call(3, true);
    let echo = json!({"name":"echo", "arguments":{"text":"sibling"}});
    let result = server.request(4, "tools/call", echo.clone());
    assert_eq!(result["structuredContent"]["text"], "sibling");
    let timeout = server.receive(IO_TIMEOUT);
    assert_eq!(timeout["id"], 3);
    assert_eq!(timeout["result"]["isError"], true);
    assert_eq!(
        timeout["result"]["content"][0]["text"],
        "tool execution timed out"
    );

    let slow = json!({"name":"slow", "arguments":{}});
    let result = server.request(5, "tools/call", slow.clone());
    assert_eq!(result["structuredContent"]["calls"], 2);

    server.start_busy_call(6, false);
    server.send(json!({
        "jsonrpc":"2.0", "method":"notifications/cancelled", "params":{"requestId":6}
    }));
    server.send(json!({"jsonrpc":"2.0", "id":7, "method":"tools/call", "params":slow}));
    let recovered = server.receive(Duration::from_secs(2));
    assert_eq!(recovered["id"], 7, "{recovered}");
    assert_eq!(recovered["result"]["structuredContent"]["calls"], 4);
    let result = server.request(8, "tools/call", echo);
    assert_eq!(result["structuredContent"]["text"], "sibling");
    server.stop()
}

#[test]
fn startup_rejects_duplicate_names_and_invalid_deadlines() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let run = |tools: &[PathBuf]| {
        Command::new(FINO)
            .args(["--mcp", "mcp", "serve", "--root"])
            .arg(root.path())
            .args(tools)
            .output()
    };

    let duplicate = run(&[fixture("echo.luau"), fixture("echo.luau")])?;
    assert!(!duplicate.status.success() && duplicate.stdout.is_empty());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("duplicate MCP tool name: echo"));

    let invalid = root.path().join("invalid.luau");
    let range = "tool timeout must be a number of seconds greater than 0 and at most 1800";
    for (timeout, expected) in [
        ("timeout = 0", range),
        ("timeout = 1800.5", range),
        ("timeout = 0/0", range),
        (
            "timeout_ms = 2500",
            "tool timeout_ms was replaced by timeout, in seconds",
        ),
    ] {
        fs::write(
            &invalid,
            fs::read_to_string(fixture("slow.luau"))?.replace("timeout = 2.5", timeout),
        )?;
        let output = run(std::slice::from_ref(&invalid))?;
        assert!(
            !output.status.success() && output.stdout.is_empty(),
            "{timeout}"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "{timeout}: {stderr}");
    }
    Ok(())
}

#[test]
fn a_single_published_artifact_keeps_the_configured_deadline() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let artifact = root.path().join("slow.finomcp");
    let source = root.path().join("extended.luau");
    fs::write(
        &source,
        fs::read_to_string(fixture("slow.luau"))?.replace("timeout = 2.5", "timeout = 10"),
    )?;
    let published = Command::new(FINO)
        .args(["--mcp", "mcp", "publish"])
        .arg(source)
        .arg("-o")
        .arg(&artifact)
        .output()?;
    assert!(published.status.success(), "{published:?}");
    let inspected = Command::new(FINO)
        .args(["--mcp", "mcp", "inspect"])
        .arg(&artifact)
        .output()?;
    assert!(inspected.status.success(), "{inspected:?}");
    let manifest: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    assert_eq!(manifest["tool"]["timeout"], 10.0);

    let mut server = Server::start(
        Command::new(FINO)
            .args(["--mcp", "mcp", "serve", "--artifact"])
            .arg(&artifact),
    )?;
    server.initialize();
    let result = server.request(2, "tools/call", json!({"name":"slow", "arguments":{}}));
    assert_eq!(result["structuredContent"]["calls"], 1);

    server.start_busy_call(3, false);
    assert_eq!(
        server.output.recv_timeout(Duration::from_millis(5200)),
        Err(mpsc::RecvTimeoutError::Timeout),
        "the configured artifact deadline must extend beyond the five-second default"
    );
    server.send(json!({
        "jsonrpc":"2.0", "method":"notifications/cancelled", "params":{"requestId":3}
    }));
    let result = server.request(4, "tools/call", json!({"name":"slow", "arguments":{}}));
    assert_eq!(result["structuredContent"]["calls"], 3);

    server.start_busy_call(5, false);
    server.stop_within(Duration::from_secs(8))?;

    // An artifact can bundle a tool field that its publisher did not know and
    // left out of the version-one manifest.
    let bytes = fs::read(&artifact)?;
    let header_len = 12;
    let length = u32::from_le_bytes(bytes[8..header_len].try_into().unwrap()) as usize;
    let source_offset = header_len + length;
    let mut manifest: Value = serde_json::from_slice(&bytes[header_len..source_offset]).unwrap();
    let with_manifest = |manifest: &Value| {
        let manifest = serde_json::to_vec(manifest).unwrap();
        let mut artifact = bytes[..8].to_vec();
        artifact.extend(u32::try_from(manifest.len()).unwrap().to_le_bytes());
        artifact.extend(manifest);
        artifact.extend(&bytes[source_offset..]);
        artifact
    };
    let tool = manifest["tool"].as_object_mut().unwrap();
    tool.remove("timeout");
    fs::write(&artifact, with_manifest(&manifest))?;
    let mut server = Server::start(
        Command::new(FINO)
            .args(["--mcp", "mcp", "serve", "--artifact"])
            .arg(&artifact),
    )?;
    server.initialize();
    let result = server.request(2, "tools/call", json!({"name":"slow", "arguments":{}}));
    assert_eq!(result["structuredContent"]["calls"], 1);
    server.stop()?;

    // A manifest from before the field was renamed is refused, not served
    // with the default deadline.
    manifest["tool"]["timeout_ms"] = json!(10000);
    fs::write(&artifact, with_manifest(&manifest))?;
    for arguments in [&["inspect"][..], &["serve", "--artifact"]] {
        let output = Command::new(FINO)
            .args(["--mcp", "mcp"])
            .args(arguments)
            .arg(&artifact)
            .output()?;
        assert!(
            !output.status.success() && output.stdout.is_empty(),
            "{output:?}"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("timeout_ms, which was replaced by timeout, in seconds")
                && stderr.contains("publish it again"),
            "{stderr}"
        );
    }
    Ok(())
}

#[test]
fn loopback_http_discovers_both_tools_and_recovers_after_a_deadline() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let mut server = Server::start(
        Command::new(FINO)
            .args(["--mcp", "mcp", "serve", "--http", "127.0.0.1:0", "--root"])
            .arg(root.path())
            .arg(fixture("slow.luau"))
            .arg(fixture("echo.luau")),
    )?;
    let endpoint = server
        .output
        .recv_timeout(IO_TIMEOUT)
        .expect("HTTP endpoint");
    assert!(endpoint.starts_with("http://127.0.0.1:") && endpoint.ends_with("/mcp"));
    let checked = Command::new(FINO)
        .args(["--mcp"])
        .arg(fixture("http-client.luau"))
        .arg(endpoint)
        .output()?;
    assert!(checked.status.success(), "{checked:?}");
    rustix::process::kill_process(
        rustix::process::Pid::from_child(&server.child),
        rustix::process::Signal::INT,
    )?;
    server.stop()
}
