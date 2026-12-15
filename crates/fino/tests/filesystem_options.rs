use std::{fs, io, process::Command};

#[test]
fn disk_provider_rejects_unknown_options_before_mutation() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::create_dir(root.join("tree"))?;
    fs::write(root.join("tree/keep"), b"keep")?;
    fs::write(root.join("source"), b"source")?;
    fs::write(root.join("target"), b"original")?;

    let script = r#"
local ctx = ...
local fs = require("@fino/fs")
local function reject(name, reason, ...)
    local ok, err = pcall(fs[name], ctx, ...)
    local expected = "fs." .. name .. ": " .. reason
    assert(not ok, "expected " .. expected)
    assert(string.find(tostring(err), expected, 1, true), tostring(err))
end

reject("mkdir", 'unknown option "parent"', "new", {parent = true})
reject("rmdir", 'unknown option "force"', "tree", {recursive = true, force = false})
reject("copy_file", 'unknown option "recursive"', "source", "target", {overwrite = true, recursive = true})
reject("copy_dir", 'unknown option "parents"', "tree", "copy", {parents = true})
reject("move_file", 'unknown option "replace"', "source", "moved", {replace = true})
reject("mkdir", "option keys must be strings", "new", {true})
"#;
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(root)
        .args(["-e", script])
        .output()?;
    assert!(output.status.success(), "{output:?}");

    assert!(!root.join("new").exists());
    assert_eq!(fs::read(root.join("tree/keep"))?, b"keep");
    assert_eq!(fs::read(root.join("target"))?, b"original");
    assert!(!root.join("copy").exists());
    assert_eq!(fs::read(root.join("source"))?, b"source");
    assert!(!root.join("moved").exists());
    Ok(())
}
