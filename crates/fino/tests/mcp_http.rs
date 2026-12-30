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

impl ChildServer {
    fn http(root: &Path, tool: &Path) -> io::Result<(Self, String)> {
        let logs = tempfile::tempdir()?;
        let ready = logs.path().join("ready");
        let server = Self(
            Command::new(FINO)
                .args(["--mcp", "mcp", "serve", "--http", "127.0.0.1:0", "--root"])
                .arg(root)
                .arg(tool)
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
        Ok((server, endpoint))
    }

    fn stop(&mut self) -> io::Result<()> {
        rustix::process::kill_process(
            rustix::process::Pid::from_child(&self.0),
            rustix::process::Signal::INT,
        )?;
        let status = wait_for(|| self.0.try_wait().ok().flatten())?;
        assert!(status.success(), "{status}");
        Ok(())
    }
}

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
    let (mut server, endpoint) = ChildServer::http(root.path(), &tool)?;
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
    io.raw_set("write_line", lua.create_function(|_, _: String| Ok(()))?)?;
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

    server.stop()?;
    Ok(())
}

#[test]
fn batch_tool_round_trips_nested_schemas_through_both_transports()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("a.txt"), "red blue\n")?;
    fs::write(root.path().join("b.txt"), "green")?;
    let tool = example("batch-tool.luau");
    let generator = example("generate-wrapper.luau");
    for path in [&tool, &generator] {
        let result = Command::new(FINO)
            .args(["--mcp", "check"])
            .arg(path)
            .output()?;
        assert!(result.status.success(), "{result:?}");
    }
    let (mut server, endpoint) = ChildServer::http(root.path(), &tool)?;
    let http = Command::new(FINO)
        .arg("--mcp")
        .arg(&generator)
        .args(["batch_summary", "--http", &endpoint])
        .output()?;
    assert!(http.status.success(), "{http:?}");
    let stdio = Command::new(FINO)
        .arg("--mcp")
        .arg(&generator)
        .args(["batch_summary", FINO, "--mcp", "mcp", "serve", "--root"])
        .arg(root.path())
        .arg(&tool)
        .output()?;
    assert!(stdio.status.success(), "{stdio:?}");
    assert_eq!(http.stdout, stdio.stdout);
    fs::write(root.path().join("batch.luau"), http.stdout)?;
    let source = r#"
--!strict
-- fino: script
local mcp = require("@fino/mcp")
local batch = require("./batch")
local json = require("@fino/json")
local io = require("@fino/io-types")
local function main(ctx: mcp.HttpContext & io.OutputContext, argv: mcp.Args)
    local result = mcp.with_http(ctx, argv[1], function(client: mcp.Client)
        local result = batch.call(client, {files = {"a.txt", "b.txt"}, include_note = true})
        local bytes: number = result.rows[1].bytes + result.rows[2].bytes
        assert(bytes == 14)
        assert(batch.call(client, {files = {"b.txt"}}).note == nil)
        local empty = batch.call(client, {files = {}})
        assert(json.is_array(empty.rows) and #empty.rows == 0)
        return result
    end)
    ctx.io.write_line(json.encode(result))
end
return main(...)
"#;
    let good = root.path().join("good.luau");
    fs::write(&good, source)?;
    let result = Command::new(FINO)
        .args(["--mcp", "check"])
        .arg(&good)
        .output()?;
    assert!(result.status.success(), "{result:?}");
    let bad = root.path().join("bad.luau");
    fs::write(&bad, source.replace("{\"a.txt\", \"b.txt\"}", "{42}"))?;
    let result = Command::new(FINO)
        .args(["--mcp", "check"])
        .arg(&bad)
        .output()?;
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains("number") && error.contains("string"),
        "{error}"
    );

    let result = Command::new(FINO)
        .arg("--mcp")
        .arg(&good)
        .arg(&endpoint)
        .output()?;
    assert!(result.status.success(), "{result:?}");
    let value: Value = serde_json::from_slice(&result.stdout)?;
    assert_eq!(
        value,
        json!({"rows": [
        {"file":"a.txt", "bytes":9, "lines":1, "words":2},
        {"file":"b.txt", "bytes":5, "lines":1, "words":1}
    ], "note":"input order"})
    );

    let invalid = Command::new(FINO)
        .current_dir(root.path())
        .args([
            "--mcp",
            "--lang",
            "luau",
            "-e",
            r#"
local batch = require("./batch")
local json = require("@fino/json")
local ok, err = pcall(batch.call, {call_tool = function()
    return {structuredContent = {rows = {{bytes = "3"}}}}
end}, {files = {"a.txt"}})
assert(not ok and string.find(tostring(err), "rows[].bytes", 1, true))
local bad, failure = pcall(batch.call, {call_tool = function()
    return {structuredContent = json.decode('{"rows":{}}')}
end}, {files = {"a.txt"}})
assert(not bad and string.find(tostring(failure), "result field: rows", 1, true))
"#,
        ])
        .output()?;
    assert!(invalid.status.success(), "{invalid:?}");
    server.stop()?;
    Ok(())
}

#[test]
fn absent_output_schema_still_requires_an_object() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let tool = root.path().join("tool.luau");
    fs::write(
        &tool,
        r#"
--!strict
return {
    tool = {
        name = "unschematized", description = "Return either an object or a list.",
        input = {type = "object", properties = {
            bad = {type = "boolean"},
            files = {type = "array", items = {type = "string"}},
        }, additionalProperties = false},
    },
    run = function(args: {bad: boolean?, files: {string}?})
        return if args.bad then {1, 2} else {ok = true, files = args.files}
    end,
}
"#,
    )?;
    let generator = example("generate-wrapper.luau");
    let output = Command::new(FINO)
        .arg("--mcp")
        .arg(&generator)
        .args(["unschematized", FINO, "--mcp", "mcp", "serve", "--root"])
        .arg(root.path())
        .arg(&tool)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let wrapper = root.path().join("wrapper.luau");
    fs::write(wrapper, output.stdout)?;
    let source = r#"
local ctx, argv = ...
local mcp = require("@fino/mcp")
local json = require("@fino/json")
local wrapper = require("./wrapper")
mcp.with_stdio(ctx, {command = argv[1], args = {"--mcp", "mcp", "serve", "--root", ".", "tool.luau"}}, function(client)
    assert(client.list_tools()[1].outputSchema == nil)
    assert(wrapper.call(client, {}).ok == true)
    assert(json.is_array(wrapper.call(client, {files = {}}).files))
    assert(client.call_tool("unschematized", {bad = true}).isError)
end)
local ok, err = pcall(wrapper.call, {call_tool = function()
    return {structuredContent = {1, 2}}
end}, {})
assert(not ok and string.find(tostring(err), "expected MCP structuredContent object", 1, true))
"#;
    let output = Command::new(FINO)
        .current_dir(root.path())
        .args(["--mcp", "--lang", "luau", "-e", source, FINO])
        .output()?;
    assert!(output.status.success(), "{output:?}");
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
local function rejects(open, target, settings, message)
    local ok, err = pcall(open, ctx, target, function() error("unexpected connection") end, settings)
    local failure = assert(mcp.failure(ctx, err))
    assert(not ok and failure.kind == "invalid" and failure.message == message, failure.message)
end
local endpoint = "http://127.0.0.1/mcp"
rejects(mcp.with_http, endpoint, {timeout = 30.001}, "HTTP timeout cannot exceed 30 seconds")
for _, open in {mcp.with_http, mcp.with_stdio} do
    local target = if open == mcp.with_http then endpoint else {command = "unused", args = {}}
    rejects(open, target, {timeout_ms = 1000}, "timeout_ms was replaced by timeout, in seconds")
    rejects(open, target, {timout = 1}, "unknown setting timout, expected on_progress or timeout")
    rejects(open, target, {1}, "unknown setting of type integer, expected on_progress or timeout")
    rejects(open, target, {timeout = 1e300}, "timeout is too large")
    for _, timeout in {0, -1, 0 / 0, math.huge, "1"} :: {any} do
        rejects(open, target, {timeout = timeout}, "timeout must be a finite number of seconds greater than 0")
    end
end
rejects(mcp.with_stdio, {command = "unused", args = {}, cwd = "."}, nil, "unknown option cwd, expected args or command")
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
    timeout = 1,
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
