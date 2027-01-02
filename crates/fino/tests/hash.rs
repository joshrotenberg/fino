use std::{fs, path::Path, process::Command};

use sha2::{Digest, Sha256};

use fino::{
    Entry, InterruptHandle, Interrupted,
    mlua::{self, Function, Lua, Value},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-hash.luau"
);
const RESULT: &str = "SHA-256 empty, ASCII, binary and block-boundary vectors";

#[test]
fn strict_checksum_fixture_runs_in_cli_and_caller_owned_vm() -> mlua::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let checked = Command::new(cli).args(["check", FIXTURE]).output()?;
    assert!(
        checked.status.success() && checked.stderr.is_empty(),
        "{checked:?}"
    );
    let run = Command::new(cli).arg(FIXTURE).output()?;
    assert!(run.status.success() && run.stderr.is_empty(), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim_end(), RESULT);
    let lua = Lua::new();
    let Entry::Script(script) = fino::load_entry(&lua, Path::new(FIXTURE))? else {
        panic!("expected a script")
    };
    assert_eq!(script.call::<String>(())?, RESULT);
    Ok(())
}

#[test]
fn enforces_the_byte_limit_and_preserves_typed_interruption() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("module.luau");
    fs::write(&path, "return require('@fino/hash')")?;
    let lua = Lua::new();
    let module = fino::load_module(&lua, &path)?;
    assert!(module.is_readonly());
    let sha256: Function = module.raw_get("sha256")?;
    let limit = 16 * 1024 * 1024;
    assert_eq!(
        sha256.call::<String>(lua.create_string(vec![0xff; limit])?)?,
        "dffab0dd410657cb30c7b2fd7f2586a4792e8472e58882b3532581f8111a646d"
    );
    for (input, message) in [
        (
            Value::String(lua.create_string(vec![0; limit + 1])?),
            "hash.sha256: input exceeds 16 MiB",
        ),
        (Value::Integer(42), "hash.sha256 expects a byte string"),
    ] {
        let err = sha256.call::<Value>(input).unwrap_err();
        assert!(err.to_string().contains(message), "{err}");
    }
    let interrupt = InterruptHandle::default();
    let err = interrupt
        .run(|| {
            assert!(interrupt.request());
            let error = sha256.call::<Value>(false).unwrap_err();
            assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
            Ok(())
        })
        .unwrap_err();
    assert!(err.downcast_ref::<Interrupted>().is_some(), "{err}");
    assert_eq!(
        sha256.call::<String>("abc")?,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    Ok(())
}

#[test]
fn checker_exposes_a_read_only_string_to_string_function() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("types.luau");
    let prefix = "--!strict\nlocal hash = require('@fino/hash')\n";
    fs::write(
        &path,
        format!("{prefix}local s: string = hash.sha256('hello')\nreturn s"),
    )?;
    fino::check_file(&path).unwrap();
    for bad in [
        "hash.sha256(42)",
        "hash.sha256(buffer.create(1))",
        "local n: number = hash.sha256('')",
        "hash.sha256 = hash.sha256",
    ] {
        fs::write(&path, format!("{prefix}{bad}"))?;
        let err = fino::check_file(&path).unwrap_err();
        assert!(err.contains("TypeError") && err.contains(bad), "{err}");
    }
    Ok(())
}

/// A script in a new directory, run by `fino` with that as its directory.
fn run_script(body: &str) {
    let temp = tempfile::tempdir().unwrap();
    let source = format!(
        r#"-- fino: script
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local host = require("@fino/host")
local ctx = host.arguments(...)
local function fails(message, ...)
    local ok, error = pcall(...)
    assert(not ok, "expected an error")
    assert(string.find(tostring(error), message, 1, true), tostring(error))
end
{body}
"#
    );
    fs::write(temp.path().join("main.luau"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg("main.luau")
        .current_dir(temp.path())
        .output()
        .unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
}

#[test]
fn files_and_pieces_give_the_digest_of_the_whole() {
    // The sizes around a block of SHA-256, a chunk of the reader, and a file
    // above the limit of `sha256`.
    let sizes = [0, 1, 63, 64, 65, 65535, 65536, 65537, 196_615, 20 << 20];
    let byte = |index: usize| (index % 251) as u8;
    let expected: Vec<String> = sizes
        .iter()
        .map(|&size| {
            let bytes: Vec<u8> = (0..size).map(byte).collect();
            format!("{{{size}, \"{:x}\"}}", Sha256::digest(bytes))
        })
        .collect();
    run_script(&format!(
        r#"
local run = {{}}
for index = 0, 250 do run[index + 1] = string.char(index) end
local cycle = table.concat(run)
for _, case in {{{}}} do
    local size, expected = case[1], case[2]
    local bytes = string.sub(string.rep(cycle, size // 251 + 1), 1, size)
    fs.write(ctx, "data.bin", bytes)
    assert(hash.sha256_file(ctx, "data.bin") == expected, `file of {{size}}`)
    for _, piece in {{1, 63, 64, 65, 65537, 17 * 1024 * 1024 + 1}} do
        if size // piece < 100000 then
            local hasher = hash.sha256_hasher()
            hasher.update("")
            for first = 1, size, piece do
                hasher.update(string.sub(bytes, first, first + piece - 1))
            end
            assert(hasher.finish() == expected, `{{size}} in pieces of {{piece}}`)
        end
    end
end
-- The vectors of FIPS 180-2.
local hasher = hash.sha256_hasher()
hasher.update("abcdbcdecdefdefgefghfghighij")
hasher.update("hijkijkljklmklmnlmnomnopnopq")
assert(hasher.finish() == "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
local million = hash.sha256_hasher()
for _ = 1, 1000 do million.update(string.rep("a", 1000)) end
assert(million.finish() == "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0")
"#,
        expected.join(", ")
    ));
}

#[test]
fn errors_name_the_function_and_leave_a_hasher_usable() {
    run_script(
        r#"
fails('hash.sha256_file "missing": ', hash.sha256_file, ctx, "missing")
fails('hash.sha256_file ".": is a directory', hash.sha256_file, ctx, ".")
fails("hash.sha256_file", hash.sha256_file, ctx, 42)
fails("hash.sha256_file: the first argument has no 'fs'", hash.sha256_file, {}, "a")
fails("hash.sha256_file: the first argument must be the script context (ctx), got string", hash.sha256_file, "a")
fails("hash.sha256_file: host does not provide fs.sha256_file", hash.sha256_file, {fs = {}}, "a")
require("@fino/task").scope(ctx, function(scope)
    fails("got a task scope", hash.sha256_file, scope, "a")
end)
assert(hash.sha256_file({fs = {sha256_file = function(path) return "digest of " .. path end}}, "a") == "digest of a")

local function provided(sha256_file)
    return {fs = {sha256_file = sha256_file}}
end
local denied = {code = "denied"}
local ok, raised = pcall(hash.sha256_file, provided(function() error(denied) end), "a")
assert(not ok and raised == denied and raised.code == "denied", tostring(raised))
fails("no such digest", hash.sha256_file, provided(function() error("no such digest") end), "a")
for _, result in {
    function() return 42 end,
    function() return nil end,
    function() return end,
    function() return "a", "b" end,
    function() return buffer.create(1) end,
} do
    fails("hash.sha256_file: fs.sha256_file must return a string", hash.sha256_file, provided(result), "a")
end

local hasher = hash.sha256_hasher()
hasher.update("a")
for _, value in {42, buffer.create(1), {}} do
    fails("hasher.update expects a byte string", hasher.update, value)
end
hasher.update("bc")
assert(hasher.finish() == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
fails("hasher.finish: the hasher has already finished", hasher.finish)
fails("hasher.update: the hasher has already finished", hasher.update, "x")
assert(table.isfrozen(hasher) and table.isfrozen(hash))
"#,
    );
}

#[cfg(unix)]
#[test]
fn a_pipe_or_a_device_is_refused_without_waiting_for_it() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let made = Command::new("mkfifo")
        .arg(temp.path().join("pipe"))
        .status()?;
    assert!(made.success());
    std::os::unix::fs::symlink("pipe", temp.path().join("link"))?;
    fs::write(
        temp.path().join("pipe.luau"),
        r#"
local hash = require("@fino/hash")
local ctx = require("@fino/host").arguments(...)
for _, path in {"pipe", "link", "/dev/null"} do
    local ok, message = pcall(hash.sha256_file, ctx, path)
    assert(not ok and string.find(tostring(message), "expected a regular file", 1, true), tostring(message))
end
"#,
    )?;
    // Nothing writes to the pipe, so an open that waits never returns.
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(temp.path())
        .arg("pipe.luau")
        .spawn()?;
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            assert!(status.success());
            return Ok(());
        }
        if started.elapsed().as_secs() >= 60 {
            child.kill()?;
            panic!("sha256_file waited for a writer");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn an_embedded_vm_hashes_in_pieces_and_stops_when_interrupted() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("module.luau");
    fs::write(&path, "return require('@fino/hash')")?;
    // Loading the module needs none of the standard libraries.
    let bare = Lua::new_with(mlua::StdLib::NONE, mlua::LuaOptions::default())?;
    fino::load_module(&bare, &path)?;
    let lua = Lua::new();
    let module = fino::load_module(&lua, &path)?;
    let new: Function = module.raw_get("sha256_hasher")?;
    let hasher: mlua::Table = new.call(())?;
    let update: Function = hasher.raw_get("update")?;
    let finish: Function = hasher.raw_get("finish")?;
    let interrupt = InterruptHandle::default();
    let err = interrupt
        .run(|| {
            assert!(interrupt.request());
            for function in [&new, &update, &finish] {
                let error = function.call::<Value>("abc").unwrap_err();
                assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
            }
            Ok(())
        })
        .unwrap_err();
    assert!(err.downcast_ref::<Interrupted>().is_some(), "{err}");
    // An interrupt inside a provider stays an interrupt.
    let file: Function = module.raw_get("sha256_file")?;
    let interrupted = InterruptHandle::default();
    let request = interrupted.clone();
    let sha256: Function = module.raw_get("sha256")?;
    let provider = lua.create_function(move |_, _: Value| {
        assert!(request.request());
        sha256.call::<String>("refused")
    })?;
    let fs_table = lua.create_table()?;
    fs_table.raw_set("sha256_file", provider)?;
    let context = lua.create_table()?;
    context.raw_set("fs", fs_table)?;
    let err = interrupted
        .run(|| {
            let error = file.call::<Value>((&context, "a")).unwrap_err();
            assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
            Ok(())
        })
        .unwrap_err();
    assert!(err.downcast_ref::<Interrupted>().is_some(), "{err}");
    // Nothing was hashed or finished while interrupted.
    update.call::<()>("abc")?;
    assert_eq!(
        finish.call::<String>(())?,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    Ok(())
}

#[test]
fn checker_knows_the_hasher_and_the_file_function() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("types.luau");
    let prefix = "--!strict\n-- fino: script\nlocal hash = require('@fino/hash')\n\
                  local ctx = require('@fino/host').arguments(...)\n";
    fs::write(
        &path,
        format!(
            "{prefix}local s: string = hash.sha256_file(ctx, 'a')\n\
             local h = hash.sha256_hasher()\nh.update(s)\nlocal t: string = h.finish()\nprint(t)"
        ),
    )?;
    fino::check_file(&path).unwrap();
    // A context type written without sha256_file still fits, as does host.Context.
    fs::write(
        &path,
        format!(
            "{prefix}local function use(mine: {{read fs: {{read read: (string) -> string}}}})\n\
             local s: string = hash.sha256_file(mine, 'a')\nlocal c: hash.FileContext = mine\n\
             print(s, c)\nend\n\
             local host = require('@fino/host')\nlocal whole: host.Context = ctx\nlocal s = hash.sha256_file(whole, 'a')\nprint(use, s)"
        ),
    )?;
    fino::check_file(&path).unwrap();
    for bad in [
        "hash.sha256_file({}, 'a')",
        "hash.sha256_file('a')",
        "hash.sha256_file(ctx, 1)",
        "hash.sha256_hasher().update(1)",
        "local n: number = hash.sha256_hasher().finish()",
    ] {
        fs::write(&path, format!("{prefix}{bad}"))?;
        let err = fino::check_file(&path).unwrap_err();
        assert!(err.contains("TypeError"), "{bad}: {err}");
    }
    Ok(())
}
