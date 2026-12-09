#![cfg(all(feature = "mcp", unix))]

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use fino::{
    InterruptHandle,
    mlua::{Function, Lua, LuaSerdeExt},
};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tower_mcp::{CallToolResult, HttpTransport, McpRouter, ToolBuilder, extract::Context};

const FINO: &str = env!("CARGO_BIN_EXE_fino");

fn example(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/mcp-file-summary")
        .join(file)
}

fn wait_for<T>(mut check: impl FnMut() -> Option<T>) -> io::Result<T> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(value) = check() {
            return Ok(value);
        }
        if Instant::now() >= until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

struct ChildServer(Child);

impl Drop for ChildServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn authored_file_summary_matches_both_transports_in_cli_and_embedding()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("notes.txt"), "one two\n\nlast word")?;
    let tool = example("tool.luau");
    let ready = root.path().join("ready");
    let mut server = ChildServer(
        Command::new(FINO)
            .args(["--mcp", "mcp", "serve", "--http", "127.0.0.1:0", "--root"])
            .arg(root.path())
            .arg(&tool)
            .stdout(fs::File::create(&ready)?)
            .stderr(Stdio::inherit())
            .spawn()?,
    );
    let endpoint = wait_for(|| {
        fs::read_to_string(&ready)
            .ok()?
            .strip_suffix('\n')
            .map(str::to_owned)
    })?;
    assert!(endpoint.starts_with("http://127.0.0.1:") && endpoint.ends_with("/mcp"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let client = reqwest::Client::builder().no_proxy().build()?;
        for (name, value, status) in [
            ("Host", "other.invalid", reqwest::StatusCode::BAD_REQUEST),
            (
                "Origin",
                "https://other.invalid",
                reqwest::StatusCode::FORBIDDEN,
            ),
        ] {
            let response = client.get(&endpoint).header(name, value).send().await?;
            assert_eq!(response.status(), status);
        }
        Ok::<_, reqwest::Error>(())
    })?;
    let http_client = example("http-client.luau");
    let check = Command::new(FINO)
        .args(["--mcp", "check"])
        .arg(&http_client)
        .output()?;
    assert!(check.status.success(), "{check:?}");
    let http = Command::new(FINO)
        .arg("--mcp")
        .arg(&http_client)
        .args([&endpoint, "notes.txt"])
        .output()?;
    assert!(http.status.success(), "{http:?}");
    let http: Value = serde_json::from_slice(&http.stdout)?;

    let stdio = Command::new(FINO)
        .arg("--mcp")
        .arg(example("client.luau"))
        .arg(FINO)
        .arg(root.path())
        .arg(&tool)
        .arg("notes.txt")
        .output()?;
    assert!(stdio.status.success(), "{stdio:?}");
    assert_eq!(http, serde_json::from_slice::<Value>(&stdio.stdout)?);
    assert_eq!(
        http["result"]["structuredContent"],
        json!({"file": "notes.txt", "bytes": 18, "lines": 3, "words": 4})
    );

    let lua = Lua::new();
    let ctx = lua.create_table()?;
    let io = lua.create_table()?;
    io.raw_set("write-line", lua.create_function(|_, _: String| Ok(()))?)?;
    ctx.raw_set("io", io)?;
    let interrupt = InterruptHandle::default();
    fino::mcp::install(&lua, &ctx, interrupt.clone())?;
    let run: Function = fino::load_module(&lua, &http_client)?.raw_get("main")?;
    for (name, fails) in [("../notes.txt", true), ("notes.txt", false)] {
        let args = lua.create_sequence_from([endpoint.as_str(), name])?;
        let report: fino::mlua::Value = interrupt.run(|| run.call((&ctx, args)))?;
        let report: Value = lua.from_value(report)?;
        if fails {
            assert_eq!(report["result"]["isError"], true);
        } else {
            assert_eq!(report, http);
        }
    }

    rustix::process::kill_process(
        rustix::process::Pid::from_child(&server.0),
        rustix::process::Signal::INT,
    )?;
    assert!(wait_for(|| server.0.try_wait().ok().flatten())?.success());
    Ok(())
}

#[test]
fn http_rejects_invalid_endpoints_and_non_loopback_binds() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let output = Command::new(FINO)
        .args(["--mcp", "mcp", "serve", "--http", "0.0.0.0:0", "--root"])
        .arg(root.path())
        .arg(example("tool.luau"))
        .output()?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("expects a loopback"));

    let source = r#"
local ctx = ...
local mcp = require("@fino/mcp")
for _, url in {"file:///tmp/tool", "http://a:b@127.0.0.1/mcp", "http://127.0.0.1/mcp#x"} do
    local ok, err = pcall(mcp.with_http, ctx, url, function() error("unexpected connection") end)
    assert(not ok and assert(mcp.failure(ctx, err)).kind == "invalid")
end
local ok, err = pcall(mcp.with_http, ctx, "http://127.0.0.1/mcp", function() end, {timeout_ms = 30001})
assert(not ok and assert(mcp.failure(ctx, err)).kind == "invalid")
"#;
    let output = Command::new(FINO)
        .args(["--mcp", "--lang", "luau", "-e", source])
        .output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(())
}

struct StopPeer {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for StopPeer {
    fn drop(&mut self) {
        let _ = self.stop.take().unwrap().send(());
        self.thread.take().unwrap().join().unwrap();
    }
}

struct RecordDrop(Arc<AtomicBool>);

impl Drop for RecordDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

#[test]
fn http_progress_and_timeout_settle_the_request_and_close_the_session()
-> Result<(), Box<dyn std::error::Error>> {
    let settled = Arc::new(AtomicBool::new(false));
    let state = settled.clone();
    let peer = McpRouter::new()
        .tool(
            ToolBuilder::new("pending")
                .extractor_handler((), move |context: Context| {
                    let state = state.clone();
                    async move {
                        let _settle = RecordDrop(state);
                        context
                            .report_progress(1.0, Some(2.0), Some("in flight"))
                            .await;
                        context.cancelled().await;
                        Ok(CallToolResult::error("cancelled"))
                    }
                })
                .build(),
        )
        .tool(
            ToolBuilder::new("fast")
                .extractor_handler((), |_: Context| async {
                    Ok(CallToolResult::json(json!({"value": 42})))
                })
                .build(),
        );

    let (ready, endpoint) = mpsc::sync_channel(1);
    let (stop, shutdown) = oneshot::channel();
    let worker = thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (app, sessions) = HttpTransport::new(peer)
                .require_sessions()
                .into_router_at_with_handle("/mcp");
            ready
                .send((format!("http://{address}/mcp"), sessions))
                .unwrap();
            tokio::select! {
                result = axum::serve(listener, app) => result.unwrap(),
                _ = shutdown => {}
            }
        });
    });
    let _stop = StopPeer {
        stop: Some(stop),
        thread: Some(worker),
    };
    let (endpoint, sessions) = endpoint.recv_timeout(Duration::from_secs(5))?;
    let lua = Lua::new();
    let ctx = lua.create_table()?;
    let interrupt = InterruptHandle::default();
    fino::mcp::install(&lua, &ctx, interrupt.clone())?;
    let run = fino::load_inline(
        &lua,
        fino::InlineLanguage::Luau,
        r#"
local ctx, endpoint = ...
local mcp = require("@fino/mcp")
local progress = false
return mcp.with_http(ctx, endpoint, function(client)
    local ok, err = pcall(client.call_tool, "pending", {})
    assert(progress, "missing live HTTP progress")
    assert(not ok and assert(mcp.failure(ctx, err)).kind == "timeout")
    return assert(client.call_tool("fast", {}).structuredContent).value
end, {
    timeout_ms = 1000,
    on_progress = function(event)
        assert(event.progress == 1 and event.total == 2 and event.message == "in flight")
        progress = true
    end,
})
"#,
    )?;
    assert_eq!(interrupt.run(|| run.call::<i32>((ctx, endpoint)))?, 42);
    wait_for(|| settled.load(Ordering::Acquire).then_some(()))?;
    assert_eq!(
        tokio::runtime::Builder::new_current_thread()
            .build()?
            .block_on(sessions.session_count()),
        0
    );
    Ok(())
}
