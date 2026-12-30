#![cfg(all(feature = "mcp", unix))]

use std::{
    fs,
    process::{Command, Output},
};

use serde_json::{Value, json};

const FINO: &str = env!("CARGO_BIN_EXE_fino");

fn success(output: Output) -> Vec<u8> {
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

#[test]
fn help_and_usage_errors_show_only_the_selected_mcp_command() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    for (command, usage, malformed) in [
        (
            "serve",
            "Usage: fino --mcp mcp serve [--http ADDRESS] --root DIRECTORY TOOL [TOOL ...]\n       fino --mcp mcp serve [--http ADDRESS] [--root DIRECTORY] --artifact ARTIFACT\n",
            &["--artifact"][..],
        ),
        (
            "publish",
            "Usage: fino --mcp mcp publish [--fs-read] TOOL -o ARTIFACT\n",
            &["tool.luau", "--bad", "tool.finomcp"],
        ),
        (
            "inspect",
            "Usage: fino --mcp mcp inspect ARTIFACT\n",
            &["one", "two"],
        ),
    ] {
        let run = |args: &[&str]| {
            Command::new(FINO)
                .current_dir(root.path())
                .args(["--mcp", "mcp", command])
                .args(args)
                .output()
        };
        for flag in ["--help", "-h"] {
            let output = run(&[flag])?;
            assert!(output.status.success(), "{command} {flag}: {output:?}");
            assert_eq!(output.stdout, usage.as_bytes());
            assert!(output.stderr.is_empty());
        }
        for args in [&[][..], malformed] {
            let output = run(args)?;
            assert_eq!(
                output.status.code(),
                Some(1),
                "{command} {args:?}: {output:?}"
            );
            assert!(output.stdout.is_empty());
            assert_eq!(output.stderr, usage.as_bytes());
        }
    }
    Ok(())
}

#[test]
fn publish_reports_existing_output_without_overwriting_it() -> std::io::Result<()> {
    use rustix::io::Errno;

    let dir = tempfile::tempdir()?;
    let tool = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/mcp-file-summary/tool.luau");
    let publish = |path: &std::path::Path| {
        Command::new(FINO)
            .args(["--mcp", "mcp", "publish"])
            .arg(&tool)
            .arg("-o")
            .arg(path)
            .output()
    };

    let path = dir.path().join("existing tool.finomcp");
    let original = b"keep this\0\xff";
    fs::write(&path, original)?;
    let output = publish(&path)?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read(&path)?, original);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains(path.to_string_lossy().as_ref()), "{error}");
    assert!(error.contains(&Errno::EXIST.to_string()), "{error}");

    let fresh = dir.path().join("new tool.finomcp");
    assert!(success(publish(&fresh)?).is_empty());
    assert!(fs::metadata(fresh)?.len() > 0);
    Ok(())
}

#[test]
fn relocated_artifact_discovers_and_calls_the_tool_without_the_source_tree()
-> Result<(), Box<dyn std::error::Error>> {
    let sources = tempfile::tempdir()?;
    let main = sources.path().join("main.luau");
    fs::write(
        sources.path().join("count.luau"),
        r#"
--!strict
return { count = function(text: string): number
    local _, count = string.gsub(text, "%S+", "")
    return count
end }
"#,
    )?;
    fs::write(
        &main,
        r#"
--!strict
local count = require("./count")
local fs = require("@fino/fs-types")
return {
    tool = {
        name = "word_count", description = "Count words in one configured file.",
        input = {type = "object", properties = {file = {type = "string"}}, required = {"file"}, additionalProperties = false},
        output = {type = "object", properties = {words = {type = "integer"}}, required = {"words"}, additionalProperties = false},
    },
    run = function(args: {file: string}, ctx: fs.Context)
        local ok, text = pcall(ctx.fs.read, args.file)
        if not ok then
            error(`caught <{text}>`, 0)
        end
        return {words = count.count(text)}
    end,
}
"#,
    )?;
    let artifact = sources.path().join("word-count.finomcp");
    let publish = || {
        Command::new(FINO)
            .args(["--mcp", "mcp", "publish", "--fs-read"])
            .arg(&main)
            .arg("-o")
            .arg(&artifact)
            .output()
    };
    success(publish()?);
    let original = fs::read(&artifact)?;
    assert_eq!(publish()?.status.code(), Some(1));
    assert_eq!(fs::read(&artifact)?, original);

    let runtime = tempfile::tempdir()?;
    let root = runtime.path();
    let artifact = root.join("--help");
    fs::write(&artifact, original)?;
    sources.close()?;
    fs::write(root.join("data.txt"), "one two three\n")?;
    let manifest: Value = serde_json::from_slice(&success(
        Command::new(FINO)
            .args(["--mcp", "mcp", "inspect", "./--help"])
            .current_dir(root)
            .output()?,
    ))?;
    assert_eq!(manifest["version"], 1);
    assert_eq!(manifest["tool"]["name"], "word_count");
    assert_eq!(manifest["capabilities"], json!(["read_file"]));
    assert!(
        manifest["modules"]
            .as_array()
            .unwrap()
            .contains(&json!("count.luau"))
    );
    assert_eq!(manifest["source_sha256"].as_str().unwrap().len(), 64);

    let missing_grant = Command::new(FINO)
        .current_dir(root)
        .args(["--mcp", "mcp", "serve", "--artifact"])
        .arg(&artifact)
        .output()?;
    assert_eq!(missing_grant.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing_grant.stderr).contains("needs --root"));
    let source = r#"
local mcp, json = require("@fino/mcp"), require("@fino/json")
local ctx, argv = ...
return mcp.with_stdio(ctx, {
    command = argv[1],
    args = {"--mcp", "mcp", "serve", "--root", ".", "--artifact", argv[2]},
}, function(client)
    local tool = client.list_tools()[1]
    assert(tool.name == "word_count" and tool.outputSchema.properties.words.type == "integer")
    assert(client.call_tool(tool.name, {file = "../data.txt"}).isError)
    return json.encode(client.call_tool(tool.name, {file = "data.txt"}).structuredContent)
end)
"#;
    let output = Command::new(FINO)
        .current_dir(root)
        .args(["--mcp", "--lang", "luau", "-e", source])
        .arg(FINO)
        .arg(&artifact)
        .output()?;
    // The server reports the tool's error, which holds the text of the one it caught.
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("caught <fs.read \"../data.txt\": expected one filename without a path>\n"),
        "{stderr}"
    );
    let result = success(output);
    assert_eq!(
        serde_json::from_slice::<Value>(&result)?,
        json!({"words":3})
    );

    let artifact_bytes = fs::read(&artifact)?;
    let mut corrupt = artifact_bytes.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    fs::write(root.join("corrupt.finomcp"), corrupt)?;
    let invalid = Command::new(FINO)
        .current_dir(root)
        .args(["--mcp", "mcp", "inspect", "corrupt.finomcp"])
        .output()?;
    assert_eq!(invalid.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("checksum mismatch"));

    let tampered = replace_tool_name(artifact_bytes)?;
    fs::write(root.join("tampered.finomcp"), tampered)?;
    let invalid = Command::new(FINO)
        .current_dir(root)
        .args([
            "--mcp",
            "mcp",
            "serve",
            "--root",
            ".",
            "--artifact",
            "tampered.finomcp",
        ])
        .output()?;
    assert_eq!(invalid.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("does not match its manifest"));
    Ok(())
}

fn replace_tool_name(mut artifact: Vec<u8>) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    const HEADER: usize = 12;
    let end = HEADER + u32::from_le_bytes(artifact[8..HEADER].try_into()?) as usize;
    let mut manifest: Value = serde_json::from_slice(&artifact[HEADER..end])?;
    manifest["tool"]["name"] = json!("other_name");
    let bytes = serde_json::to_vec(&manifest)?;
    let source = artifact.split_off(end);
    artifact.truncate(8);
    artifact.extend_from_slice(&u32::try_from(bytes.len())?.to_le_bytes());
    artifact.extend_from_slice(&bytes);
    artifact.extend_from_slice(&source);
    Ok(artifact)
}

#[test]
fn a_root_does_not_grant_filesystem_access_to_an_artifact_without_it()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("probe.luau");
    fs::write(
        &source,
        r#"
--!strict
return {
    tool = {
        name = "probe", description = "Report available capabilities.",
        input = {type = "object", properties = {}, additionalProperties = false},
    },
    run = function(_: {}, ctx: {fs: unknown?})
        return {has_filesystem = ctx.fs ~= nil}
    end,
}
"#,
    )?;
    let package = temp.path().join("probe.finomcp");
    success(
        Command::new(FINO)
            .args(["--mcp", "mcp", "publish"])
            .arg(source)
            .arg("-o")
            .arg(package)
            .output()?,
    );
    let result = success(
        Command::new(FINO)
            .current_dir(temp.path())
            .args([
                "--mcp",
                "--lang",
                "luau",
                "-e",
                r#"
local ctx, argv = ...
local mcp = require("@fino/mcp")
for _, args in {
    {"--mcp", "mcp", "serve", "--artifact", "probe.finomcp"},
    {"--mcp", "mcp", "serve", "--root", ".", "--artifact", "probe.finomcp"},
} do
    mcp.with_stdio(ctx, {command = argv[1], args = args}, function(client)
        local value = client.call_tool("probe", {}).structuredContent
        assert(value and value.has_filesystem == false)
    end)
end
return "ungranted"
"#,
            ])
            .arg(FINO)
            .output()?,
    );
    assert_eq!(result, b"ungranted\n");
    Ok(())
}

#[test]
fn offline_launcher_rejects_unapproved_inputs_before_starting_an_engine()
-> Result<(), Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::symlink;

    let workspace = tempfile::tempdir()?;
    let dir = workspace.path();
    let pack = dir.join("pack.smolmachine");
    let artifact = dir.join("summary.finomcp");
    let absent_engine = dir.join("absent-engine");
    let sample = b"not an actual Smol pack";
    fs::write(&pack, sample)?;
    let digest = format!("{:x}", Sha256::digest(sample));
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/mcp-file-summary/tool.luau");
    success(
        Command::new(FINO)
            .args(["--mcp", "mcp", "publish", "--fs-read"])
            .arg(fixture)
            .arg("-o")
            .arg(&artifact)
            .output()?,
    );
    let no_grant = dir.join("no-grant.finomcp");
    success(
        Command::new(FINO)
            .args(["--mcp", "mcp", "publish"])
            .arg(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("examples/mcp-file-summary/tool.luau"),
            )
            .arg("-o")
            .arg(&no_grant)
            .output()?,
    );
    fs::write(dir.join("outside.txt"), "not staged")?;
    fs::create_dir(dir.join("inputs"))?;
    symlink("../outside.txt", dir.join("inputs/link.txt"))?;

    let wrong_digest = "0".repeat(64);
    for (hash, target, input_args, expected) in [
        (
            wrong_digest.as_str(),
            &artifact,
            &[][..],
            "pack SHA-256 does not match",
        ),
        (digest.as_str(), &artifact, &[][..], "needs --root"),
        (
            digest.as_str(),
            &artifact,
            &["--root", "inputs", "--input", "../outside.txt"][..],
            "expects a basename",
        ),
        (
            digest.as_str(),
            &artifact,
            &["--root", "inputs", "--input", "link.txt"][..],
            "could not stage input \"link.txt\"",
        ),
        (
            digest.as_str(),
            &no_grant,
            &["--root", "inputs", "--input", "link.txt"][..],
            "does not declare read_file",
        ),
    ] {
        let output = Command::new(FINO)
            .current_dir(dir)
            .args(["--mcp", "mcp", "serve-offline", "--engine"])
            .arg(&absent_engine)
            .arg("--pack")
            .arg(&pack)
            .args(["--pack-sha256", hash, "--guest-runner"])
            .arg(&pack)
            .arg("--artifact")
            .arg(target)
            .args(input_args)
            .output()?;
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && output.stdout.is_empty());
        assert!(message.contains(expected), "{message}");
    }
    Ok(())
}
