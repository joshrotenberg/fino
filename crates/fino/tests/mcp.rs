use std::{path::Path, process::Command};

const FINO: &str = env!("CARGO_BIN_EXE_fino");

fn example(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/mcp-file-summary")
        .join(name)
}

#[test]
fn checking_and_running_require_opt_in() -> std::io::Result<()> {
    let script = example("client.luau");
    for flags in [&[][..], &["check"][..]] {
        let output = Command::new(FINO).args(flags).arg(&script).output()?;
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("@fino/mcp requires opt-in"), "{error}");
    }
    #[cfg(not(feature = "mcp"))]
    {
        let output = Command::new(FINO).args(["--mcp", "-e", "42"]).output()?;
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("build with --features mcp"), "{error}");
    }
    Ok(())
}

#[cfg(feature = "mcp")]
#[test]
fn the_import_checks_and_rejects_non_object_arguments() -> std::io::Result<()> {
    for source in ["client.luau", "tool.luau"] {
        let output = Command::new(FINO)
            .args(["--mcp", "check"])
            .arg(example(source))
            .output()?;
        assert!(output.status.success(), "{output:?}");
    }
    let source = r#"--!strict
local mcp = require("@fino/mcp")
return function(c: mcp.Client) return c.call_tool("file_summary", 42) end"#;
    let output = Command::new(FINO)
        .args(["--mcp", "check", "-e", source])
        .output()?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("Object") && error.contains("number"),
        "{error}"
    );
    Ok(())
}

#[cfg(all(feature = "mcp", unix))]
mod stdio {
    use std::{
        fs,
        os::unix::fs::symlink,
        thread,
        time::{Duration, Instant},
    };

    use fino::{
        InterruptHandle,
        mlua::{Function, Lua, LuaSerdeExt},
    };
    use rustix::{
        io::Errno,
        process::{Pid, test_kill_process},
    };
    use serde_json::{Value, from_str, json};

    use super::*;

    fn peer() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcp-stdio-peer.luau")
    }

    #[test]
    fn serve_reports_the_missing_root_path_and_os_cause() -> std::io::Result<()> {
        let parent = tempfile::tempdir()?;
        let root = parent.path().join("missing-root");
        let output = Command::new(FINO)
            .args(["--mcp", "mcp", "serve", "--root"])
            .arg(&root)
            .arg(example("tool.luau"))
            .output()?;
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(root.to_string_lossy().as_ref()), "{error}");
        assert!(error.contains(&Errno::NOENT.to_string()), "{error}");
        Ok(())
    }

    #[test]
    fn stdio_streams_progress_and_classifies_failures_in_cli_and_host()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let script = dir.path().join("client.luau");
        let source = r#"
--!strict
-- fino: script
local mcp = require("@fino/mcp")
local host = require("@fino/host")
local function run(ctx: host.Context & mcp.Context, args: mcp.Args)
    local marker = args[3]
    local seen = 0
    local burst = 0
    local active: mcp.Client? = nil
    mcp.with_stdio(ctx, {command = args[1], args = {args[2], marker}}, function(client: mcp.Client)
        active = client
        assert(client.list_tools()[1].name == "progress")
        assert(assert(client.call_tool("progress", {}).structuredContent).value == 42)
        assert(seen == 1)
        assert(assert(client.call_tool("burst", {}).structuredContent).value == 42)
        assert(burst == 80)
        local ok, err = pcall(client.call_tool, "invalid", {})
        local failure = assert(mcp.failure(ctx, err))
        assert(not ok and failure.kind == "protocol" and failure.code == -32602)
        local validShape, shapeError = pcall(client.call_tool, "bad_shape", {})
        assert(not validShape and assert(mcp.failure(ctx, shapeError)).kind == "protocol")
        assert(assert(client.call_tool("number", {text = "1e15"}).structuredContent).value == 1e15)
        for _, text in {"9007199254740993", "123456789012345678901", "-123456789012345678901"} do
            local exact, unsafe = pcall(client.call_tool, "number", {text = text})
            assert(not exact, text)
            assert(string.find(tostring(unsafe), "integer exceeds the safe Luau range") ~= nil)
            local listed, unlisted = pcall(client.list_tools)
            assert(not listed, text)
            assert(string.find(tostring(unlisted), "integer exceeds the safe Luau range") ~= nil)
        end
        local completed, timeout = pcall(client.call_tool, "pending", {})
        assert(not completed and assert(mcp.failure(ctx, timeout)).kind == "timeout")
        assert(assert(client.call_tool("fast", {}).structuredContent).value == 42)
        assert(ctx.fs.read(marker .. ".cancelled") == ctx.fs.read(marker .. ".pending"))
        assert(seen == 1)
        return true
    end, {
        timeout = 0.9,
        on_progress = function(event: mcp.Progress)
            if event.message == "burst" then
                assert(event.progress > burst)
                burst = event.progress
                return
            end
            assert(event.progress == 1 and event.total == 2)
            assert(event.message == "waiting for callback")
            seen += 1
            local client = assert(active)
            local ok, err = pcall(client.list_tools)
            assert(not ok and assert(mcp.failure(ctx, err)).kind == "busy")
            ctx.fs.write(marker, "finished callback")
        end,
    })
    return seen
end

return run(...)
"#;
        fs::write(&script, source)?;
        let check = Command::new(FINO)
            .args(["--mcp", "check"])
            .arg(&script)
            .output()?;
        assert!(check.status.success(), "{check:?}");
        let peer = peer();
        let cli = Command::new(FINO)
            .arg("--mcp")
            .arg(&script)
            .arg(FINO)
            .arg(&peer)
            .arg(dir.path().join("cli"))
            .output()?;
        assert!(cli.status.success(), "{cli:?}");

        let lua = Lua::new();
        let interrupt = InterruptHandle::default();
        let ctx = fino::standard_context(&lua, interrupt.clone())?;
        ctx.raw_set("fs", fino::disk_filesystem(&lua)?)?;
        fino::mcp::install(&lua, &ctx, interrupt.clone())?;
        let fino::Entry::Script(main) = fino::load_entry(&lua, &script)? else {
            panic!("expected script")
        };
        let argv = lua.create_sequence_from([
            FINO,
            peer.to_str().unwrap(),
            dir.path().join("host").to_str().unwrap(),
        ])?;
        assert_eq!(interrupt.run(|| main.call::<i32>((&ctx, argv)))?, 1);
        Ok(())
    }

    #[test]
    fn session_and_progress_callbacks_raise_the_original_value()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let lua = Lua::new();
        let interrupt = InterruptHandle::default();
        let ctx = lua.create_table()?;
        fino::mcp::install(&lua, &ctx, interrupt.clone())?;
        let source = r#"
local ctx, runner, peer, marker = ...
local mcp = require("@fino/mcp")
local server = {command = runner, args = {peer, marker}}
local refusal = {code = "x"}
local ok, err = pcall(mcp.with_stdio, ctx, server, function() error(refusal) end)
assert(not ok and rawequal(err, refusal), "session callback")

local inner = nil
ok, err = pcall(mcp.with_stdio, ctx, server, function(client)
    local _
    _, inner = pcall(client.call_tool, "burst", {})
    error(inner)
end, {on_progress = function() error(refusal) end})
assert(rawequal(inner, refusal), "progress callback")
assert(not ok and rawequal(err, refusal), "progress callback outside the session")
"#;
        let main = fino::load_inline(&lua, fino::InlineLanguage::Luau, source)?;
        let marker = root.path().join("marker");
        interrupt
            .run(|| main.call::<()>((&ctx, FINO, peer().to_str(), marker.to_str().unwrap())))?;
        Ok(())
    }

    #[test]
    fn stdio_obeys_host_deadline_and_interrupt_and_reaps_before_vm_reuse()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let lua = Lua::new();
        let interrupt = InterruptHandle::default();
        let ctx = lua.create_table()?;
        fino::mcp::install(&lua, &ctx, interrupt.clone())?;
        let source = r#"
local ctx, runner, peer, marker, name = ...
local mcp = require("@fino/mcp")
return mcp.with_stdio(ctx, {
    command = "/bin/sh",
    args = {"-c", 'echo $$ > "$1.pid"; shift; exec "$@"', "fino-test",
        marker, runner, peer, marker},
}, function(client)
    return client.call_tool(name, {}).structuredContent.value
end)
"#;
        let main = fino::load_inline(&lua, fino::InlineLanguage::Luau, source)?;
        let peer = peer();
        let peer = peer.to_str().unwrap();
        let deadline_marker = root.path().join("deadline");
        let deadline_name = deadline_marker.to_str().unwrap();
        let start = Instant::now();
        let error = interrupt
            .run_until(start + Duration::from_millis(850), || {
                main.call::<i32>((&ctx, FINO, peer, deadline_name, "pending"))
            })
            .unwrap_err();
        assert!(
            error.downcast_ref::<fino::DeadlineExceeded>().is_some(),
            "{error}"
        );
        assert!(start.elapsed() < Duration::from_secs(4));
        assert_reaped(&deadline_marker.with_extension("pid"))?;

        let signal_marker = root.path().join("signal");
        let pending = signal_marker.with_extension("pending");
        let handle = interrupt.clone();
        let signal = thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(4);
            while !pending.exists() && Instant::now() < end {
                thread::sleep(Duration::from_millis(5));
            }
            pending.exists() && handle.request()
        });
        let result = interrupt.run(|| {
            main.call::<i32>((&ctx, FINO, peer, signal_marker.to_str().unwrap(), "pending"))
        });
        assert!(signal.join().unwrap(), "peer did not reach pending call");
        let error = result.unwrap_err();
        assert!(
            error.downcast_ref::<fino::Interrupted>().is_some(),
            "{error}"
        );
        assert_reaped(&signal_marker.with_extension("pid"))?;
        let fresh = root.path().join("fresh");
        assert_eq!(
            interrupt.run(|| {
                main.call::<i32>((&ctx, FINO, peer, fresh.to_str().unwrap(), "fast"))
            })?,
            42
        );
        assert_reaped(&fresh.with_extension("pid"))?;
        Ok(())
    }

    fn assert_reaped(path: &Path) -> std::io::Result<()> {
        let pid = fs::read_to_string(path)?.trim().parse().unwrap();
        assert_eq!(
            test_kill_process(Pid::from_raw(pid).unwrap()),
            Err(Errno::SRCH)
        );
        Ok(())
    }

    #[test]
    fn a_served_tool_cannot_replace_a_builtin_for_later_calls()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let tool = dir.path().join("tool.luau");
        fs::write(
            &tool,
            r#"
return {
    tool = {
        name = "patch",
        description = "Try to replace string.upper, and replace builtin names in _G.",
        input = {
            type = "object",
            properties = {fail = {type = "boolean"}},
            additionalProperties = false,
        },
        output = {
            type = "object",
            properties = {
                replaced = {type = "boolean"},
                upper = {type = "string"},
                found = {type = "string"},
                left = {type = "string"},
            },
            required = {"replaced", "upper", "found", "left"},
        },
    },
    run = function(args)
        local replaced = pcall(function()
            string.upper = function() return "patched" end
        end) or pcall(function()
            getmetatable("").__index = {upper = function() return "patched" end}
        end)
        -- What an earlier call left under the builtins' names.
        local found = rawget(_G, "type")(1) .. " " .. tostring(rawget(_G, "string") == string)
        _G.type = function() return "patched" end
        _G.string = {}
        if args.fail then error("failed after replacing builtins") end
        return {
            replaced = replaced,
            upper = string.upper("a") .. ("b"):upper(),
            found = found,
            left = _G.type(1) .. " " .. tostring(rawget(_G, "string") == string),
        }
    end,
}
"#,
        )?;
        let script = dir.path().join("client.luau");
        fs::write(
            &script,
            r#"
-- fino: script
local mcp = require("@fino/mcp")
local ctx, argv = ...
local serve = {"--mcp", "mcp", "serve", "--root", argv[2], argv[3]}
return mcp.with_stdio(ctx, {command = argv[1], args = serve}, function(client)
    local calls = 0
    for call = 1, 4 do
        if call == 3 then
            assert(client.call_tool("patch", {fail = true}).isError)
        else
            local result = assert(client.call_tool("patch", {}).structuredContent)
            assert(result.replaced == false and result.upper == "AB")
            assert(result.found == "number true", result.found)
            assert(result.left == "patched false", result.left)
        end
        calls += 1
    end
    return calls
end)
"#,
        )?;
        let output = Command::new(FINO)
            .arg("--mcp")
            .arg(&script)
            .arg(FINO)
            .arg(dir.path())
            .arg(&tool)
            .output()?;
        assert!(output.status.success(), "{output:?}");
        Ok(())
    }

    #[test]
    fn the_cli_and_an_embedded_vm_discover_and_call_the_same_tool()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let filename = "notes.txt";
        fs::write(root.path().join(filename), "alpha café\r\n\ntwo\twords")?;
        symlink(root.path().join(filename), root.path().join("link.txt"))?;
        let tool = example("tool.luau");
        let args = [
            FINO,
            root.path().to_str().unwrap(),
            tool.to_str().unwrap(),
            filename,
        ];
        let expected = json!({"file": filename, "bytes": 23, "lines": 3, "words": 4});

        let lua = Lua::new();
        let ctx = lua.create_table()?;
        let io = lua.create_table()?;
        io.raw_set("write_line", lua.create_function(|_, _: String| Ok(()))?)?;
        ctx.raw_set("io", io)?;
        let interrupt = InterruptHandle::default();
        fino::mcp::install(&lua, &ctx, interrupt.clone())?;

        let script = example("client.luau");
        let output = Command::new(FINO)
            .arg("--mcp")
            .arg(&script)
            .args(args)
            .output()?;
        assert!(output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout)?;
        assert_eq!(report["tools"][0]["name"], "file_summary");
        assert_eq!(
            report["tools"][0]["inputSchema"]["required"],
            json!(["file"])
        );
        assert_eq!(
            report["tools"][0]["outputSchema"]["properties"]["bytes"]["type"],
            "integer"
        );
        assert_eq!(report["result"]["structuredContent"], expected);
        assert_eq!(
            from_str::<Value>(report["result"]["content"][0]["text"].as_str().unwrap())?,
            expected
        );

        let entry: Function = fino::load_module(&lua, &script)?.raw_get("main")?;
        let argv = lua.create_sequence_from(args)?;
        let embedded: fino::mlua::Value = interrupt.run(|| entry.call((&ctx, argv)))?;
        let embedded: Value = lua.from_value(embedded)?;
        assert_eq!(embedded["tools"], report["tools"]);
        assert_eq!(embedded["result"]["structuredContent"], expected);

        for bad_name in ["missing.txt", "../notes.txt", "link.txt"] {
            let output = Command::new(FINO)
                .arg("--mcp")
                .arg(&script)
                .args(&args[..3])
                .arg(bad_name)
                .output()?;
            assert!(output.status.success(), "{output:?}");
            let report: Value = serde_json::from_slice(&output.stdout)?;
            assert_eq!(report["result"]["isError"], true, "{report}");
        }
        Ok(())
    }

    #[test]
    fn checks_and_calls_a_wrapper_generated_from_live_tool_schemas()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let filename = "notes.txt";
        fs::write(root.join(filename), "alpha café\r\n\ntwo\twords")?;
        let root_arg = root.to_str().unwrap();
        let tool = example("tool.luau");
        let tool_arg = tool.to_str().unwrap();
        let check = |path: &Path| {
            Command::new(FINO)
                .args(["--mcp", "check"])
                .arg(path)
                .output()
        };

        let generator = example("generate-wrapper.luau");
        let output = check(&generator)?;
        assert!(output.status.success(), "{output:?}");
        let generate = |name| {
            Command::new(FINO)
                .arg("--mcp")
                .arg(&generator)
                .args([
                    name, FINO, "--mcp", "mcp", "serve", "--root", root_arg, tool_arg,
                ])
                .output()
        };
        let output = generate("file_summary")?;
        assert!(output.status.success(), "{output:?}");
        let wrapper = "file-summary-tool.luau";
        assert_eq!(output.stdout, fs::read(example(wrapper))?, "wrapper drift");
        fs::write(root.join(wrapper), output.stdout)?;
        fs::copy(example("types.luau"), root.join("types.luau"))?;

        let expected = json!({"file": filename, "bytes": 23, "lines": 3, "words": 4});
        let (name, field, bad_field) = ("typed-client.luau", "{file = argv[4]}", "{file = 42}");
        let script = root.join(name);
        fs::copy(example(name), &script)?;
        let checked = check(&script)?;
        assert!(checked.status.success(), "{checked:?}");
        let run = Command::new(FINO)
            .arg("--mcp")
            .arg(&script)
            .args([FINO, root_arg, tool_arg, filename])
            .output()?;
        assert!(run.status.success(), "{run:?}");
        assert_eq!(serde_json::from_slice::<Value>(&run.stdout)?, expected);

        let source = fs::read_to_string(&script)?;
        assert_eq!(source.matches(field).count(), 1);
        let bad = script.with_file_name(format!("bad-{name}"));
        fs::write(&bad, source.replace(field, bad_field))?;
        let checked = check(&bad)?;
        assert_eq!(checked.status.code(), Some(1), "{checked:?}");
        let error = String::from_utf8_lossy(&checked.stderr);
        assert!(
            error.contains(&format!("bad-{name}:"))
                && error.contains(bad_field)
                && error.contains("Expected this to be 'string', but got 'number'"),
            "{error}"
        );
        let missing = generate("missing_tool")?;
        assert_eq!(missing.status.code(), Some(1), "{missing:?}");
        assert!(missing.stdout.is_empty(), "{missing:?}");
        assert!(String::from_utf8_lossy(&missing.stderr).contains("tool not found: missing_tool"));
        Ok(())
    }

    #[test]
    fn generated_wrapper_preserves_optional_filters_and_checks_enum_members()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let tool =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcp-metrics-tool.luau");
        let generator = Command::new(FINO)
            .arg("--mcp")
            .arg(example("generate-wrapper.luau"))
            .args(["select_metrics", FINO, "--mcp", "mcp", "serve", "--root"])
            .arg(dir.path())
            .arg(&tool)
            .output()?;
        assert!(generator.status.success(), "{generator:?}");
        fs::write(dir.path().join("metrics.luau"), generator.stdout)?;
        let script = dir.path().join("client.luau");
        let source = r#"--!strict
-- fino: script
local json = require("@fino/json")
local mcp = require("@fino/mcp")
local metrics = require("./metrics")

local function main(ctx: mcp.Context, argv: mcp.Args)
    mcp.with_stdio(ctx, {command = argv[1], args = {"--mcp", "mcp", "serve", "--root", argv[2], argv[3]}}, function(client)
        local omitted = metrics.call(client, {})
        assert(omitted.metrics == nil and omitted.limit == nil)
        local empty = metrics.call(client, {metrics = {}})
        assert(json.encode(empty.metrics) == "[]")
        local selected = metrics.call(client, {metrics = {"words"}, limit = 2})
        assert(json.encode(selected.metrics) == '["words"]' and selected.limit == 2)
        return true
    end)
end

return main(...)
"#;
        fs::write(&script, source)?;
        let check = || {
            Command::new(FINO)
                .args(["--mcp", "check"])
                .arg(&script)
                .output()
        };
        let checked = check()?;
        assert!(checked.status.success(), "{checked:?}");
        let output = Command::new(FINO)
            .arg("--mcp")
            .arg(&script)
            .arg(FINO)
            .arg(dir.path())
            .arg(tool)
            .output()?;
        assert!(output.status.success(), "{output:?}");

        fs::write(
            &script,
            source.replace(r#"{"words"}"#, r#"{"unknown-metric"}"#),
        )?;
        let invalid = check()?;
        assert_eq!(invalid.status.code(), Some(1), "{invalid:?}");
        assert!(
            String::from_utf8_lossy(&invalid.stderr).contains("unknown-metric"),
            "{invalid:?}"
        );
        Ok(())
    }

    #[test]
    fn callbacks_close_the_server_and_expire_the_session_on_success_and_failure()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let pidfile = root.path().join("pid");
        let tool = example("tool.luau");
        let argv_pidfile = pidfile.to_str().unwrap().to_owned();
        let args = [
            FINO,
            root.path().to_str().unwrap(),
            tool.to_str().unwrap(),
            &argv_pidfile,
        ];
        let source = r#"
local ctx, argv = ...
local mcp = require("@fino/mcp")
for _, fail in {false, true} do
    local escaped
    local ok, value = pcall(mcp.with_stdio, ctx, {
        command = "/bin/sh",
        args = {"-c", 'echo $$ > "$1"; shift; exec "$@"', "fino-test", argv[4],
                argv[1], "--mcp", "mcp", "serve", "--root", argv[2], argv[3]},
    }, function(client)
        escaped = client
        assert(#client.list_tools() == 1)
        if fail then error("callback failure") end
        return 42
    end)
    if fail then
        assert(not ok and string.find(tostring(value), "callback failure", 1, true))
    else
        assert(ok and value == 42)
    end
    assert(escaped and not pcall(escaped.list_tools))
    assert_reaped()
end
"#;
        let lua = Lua::new();
        let ctx = lua.create_table()?;
        let interrupt = InterruptHandle::default();
        fino::mcp::install(&lua, &ctx, interrupt)?;
        lua.globals().raw_set(
            "assert_reaped",
            lua.create_function(move |_, ()| {
                let pid: i32 = fs::read_to_string(&pidfile)?
                    .trim()
                    .parse()
                    .map_err(fino::mlua::Error::external)?;
                assert_eq!(
                    test_kill_process(Pid::from_raw(pid).unwrap()),
                    Err(Errno::SRCH)
                );
                Ok(())
            })?,
        )?;
        let entry = fino::load_inline(&lua, fino::InlineLanguage::Luau, source)?;
        entry.call::<()>((ctx, lua.create_sequence_from(args)?))?;
        Ok(())
    }
}
