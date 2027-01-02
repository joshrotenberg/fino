//! What `fs` does after an interruption: it raises one that the script has not
//! seen, an ending host and an expired deadline, and otherwise works.
#![cfg(unix)]

use std::{
    fs, io,
    os::unix::{fs::symlink, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use fino::{
    InlineLanguage, InterruptHandle,
    mlua::{self, Function, Lua, Table},
};
use rustix::process::{Pid, Signal, kill_process};
use tempfile::TempDir;

/// Every function of `@fino/fs`, the `poll` of a watch and the functions of
/// `@lune/fs`. Without a name it returns the functions it does not call.
const CALLS: &str = r#"
local fs = require("@fino/fs")
local lune = require("@lune/fs")
local task = require("@fino/task")
local ctx, dir, name, arrange, reset, results = ...
local function at(entry) return `{dir}/{entry}` end
local watching
local calls = {
    read = function() fs.read(ctx, at("file")) end,
    read_bounded = function() fs.read_bounded(ctx, at("file"), 100) end,
    read_lines = function() fs.read_lines(ctx, at("file")) end,
    write = function() fs.write(ctx, at("new"), "x") end,
    write_new = function() fs.write_new(ctx, at("new"), "x", 384) end,
    remove_file = function() fs.remove_file(ctx, at("file")) end,
    copy_file = function() fs.copy_file(ctx, at("file"), at("new")) end,
    copy_dir = function() fs.copy_dir(ctx, at("tree"), at("new")) end,
    move_file = function() fs.move_file(ctx, at("file"), at("new")) end,
    symlink = function() fs.symlink(ctx, at("file"), at("new")) end,
    read_link = function() fs.read_link(ctx, at("link")) end,
    hard_link = function() fs.hard_link(ctx, at("file"), at("new")) end,
    mkdir = function() fs.mkdir(ctx, at("new")) end,
    rmdir = function() fs.rmdir(ctx, at("empty")) end,
    metadata = function() fs.metadata(ctx, at("file")) end,
    list = function() fs.list(ctx, dir) end,
    walk = function() for _ in fs.walk(ctx, dir) do end end,
    glob = function() fs.glob(ctx, dir, "**/*") end,
    temp_dir = function(scope) fs.temp_dir(ctx, scope, dir) end,
    temp_file = function(scope) fs.temp_file(ctx, scope, dir) end,
    lune_read_file = function() lune.readFile(at("file")) end,
    lune_read_dir = function() lune.readDir(dir) end,
    watch = function(scope) fs.watch(ctx, scope, dir) end,
    watch_poll = function() watching.poll() end,
}
if name == nil then
    local missing = {}
    for function_name in fs do
        if calls[function_name] == nil then table.insert(missing, function_name) end
    end
    local names = {}
    for call in calls do table.insert(names, call) end
    return names, missing
end
task.scope(ctx, function(scope)
    -- Opened before the state is arranged, on a directory that `reset` keeps.
    if name == "watch_poll" then watching = fs.watch(ctx, scope, at("..")) end
    arrange()
    for _ = 1, 2 do
        reset()
        local ok, message = pcall(calls[name], scope)
        table.insert(results, if ok then "ok" else tostring(message))
    end
end)
return
"#;

struct Host {
    lua: Lua,
    interrupt: InterruptHandle,
    ctx: Table,
    script: Function,
    dir: TempDir,
}

impl Host {
    fn new(source: &str) -> mlua::Result<Self> {
        let lua = Lua::new();
        let interrupt = InterruptHandle::default();
        let ctx = fino::standard_context(&lua, interrupt.clone())?;
        let filesystem = fino::disk_filesystem(&lua)?;
        fino::install_lune_fs(&lua, &filesystem)?;
        ctx.raw_set("fs", filesystem)?;
        ctx.raw_set("path", fino::native_paths(&lua)?)?;
        let script = fino::load_inline(&lua, InlineLanguage::Luau, source)?;
        Ok(Self {
            lua,
            interrupt,
            ctx,
            script,
            dir: TempDir::new()?,
        })
    }

    /// Requests an interruption and has the script receive it.
    fn caught(interrupt: &InterruptHandle) {
        assert!(interrupt.request());
        assert!(interrupt.check().is_err());
    }
}

/// Puts the files that the calls use back as they were.
fn fixtures(root: &Path) -> io::Result<()> {
    if root.exists() {
        fs::remove_dir_all(root)?;
    }
    fs::create_dir_all(root.join("tree"))?;
    fs::create_dir(root.join("empty"))?;
    fs::write(root.join("file"), "one\ntwo\n")?;
    fs::write(root.join("tree/inner"), "x")?;
    symlink(root.join("file"), root.join("link"))
}

#[derive(Clone, Copy, Debug)]
enum State {
    Caught,
    Pending,
    Ending,
    Expired,
}

#[test]
fn every_fs_function_follows_one_rule() -> mlua::Result<()> {
    let host = Host::new(CALLS)?;
    let root = host.dir.path().join("fixtures");
    let dir = root.to_str().unwrap().to_owned();
    let (names, missing): (Vec<String>, Vec<String>) =
        host.script.call((&host.ctx, dir.as_str()))?;
    assert!(missing.is_empty(), "{missing:?}");

    for name in &names {
        for state in [State::Caught, State::Pending, State::Ending, State::Expired] {
            // Opening a watch can take a while on a loaded machine.
            let limit = Duration::from_millis(if name == "watch_poll" { 2000 } else { 200 });
            let interrupt = host.interrupt.clone();
            let arrange = host.lua.create_function(move |_, ()| {
                match state {
                    State::Caught => Host::caught(&interrupt),
                    State::Pending => assert!(interrupt.request()),
                    State::Ending => assert!(interrupt.request_end()),
                    State::Expired => thread::sleep(limit + Duration::from_millis(50)),
                }
                Ok(())
            })?;
            let fixtures_root = root.clone();
            let reset = host.lua.create_function(move |_, ()| {
                fixtures(&fixtures_root).map_err(mlua::Error::external)
            })?;
            fixtures(&root)?;
            let results = host.lua.create_table()?;
            let call = || {
                host.script.call::<()>((
                    &host.ctx,
                    dir.as_str(),
                    name.as_str(),
                    arrange,
                    reset,
                    &results,
                ))
            };
            // The operation itself ends with the interruption or the deadline.
            let _ = match state {
                State::Expired => host.interrupt.run_until(Instant::now() + limit, call),
                _ => host.interrupt.run(call),
            };
            let results: Vec<String> = results.sequence_values().collect::<mlua::Result<_>>()?;
            let expected = match state {
                State::Caught => ["ok", "ok"],
                State::Pending => ["evaluation interrupted", "ok"],
                State::Ending => ["evaluation interrupted"; 2],
                State::Expired => ["evaluation deadline exceeded"; 2],
            };
            assert!(
                results.len() == 2
                    && results
                        .iter()
                        .zip(expected)
                        .all(|(result, expected)| result.contains(expected)),
                "{name} {state:?}: {results:?}"
            );
        }
    }
    Ok(())
}

// The chunk returns a function, so the modules are loaded before a test
// interrupts: `require` raises afterwards.
const TIMED: &str = r#"
local task = require("@fino/task")
return function(ctx, inside, state)
    return task.with_timeout(ctx, 5, function()
        state.ran = true
        inside()
        return "returned"
    end)
end
"#;

/// Runs `with_timeout` in an operation whose interruption the script has
/// received, after `before` and with `inside` in its body.
fn clean_up(
    before: impl Fn(&InterruptHandle) + 'static,
    inside: impl Fn(&InterruptHandle) + Send + 'static,
) -> mlua::Result<(mlua::Result<String>, bool)> {
    let host = Host::new(TIMED)?;
    let interrupt = host.interrupt.clone();
    let inside = host.lua.create_function(move |_, ()| {
        inside(&interrupt);
        Ok(())
    })?;
    let state = host.lua.create_table()?;
    let timed: Function = host.script.call(())?;
    let mut result = None;
    let _ = host.interrupt.run(|| {
        Host::caught(&host.interrupt);
        before(&host.interrupt);
        result = Some(timed.call::<String>((&host.ctx, inside, &state)));
        Ok(())
    });
    let ran = state.contains_key("ran")?;
    Ok((result.unwrap(), ran))
}

fn assert_interrupted(result: &mlua::Result<String>) {
    let error = result.as_ref().unwrap_err().to_string();
    assert!(error.contains("evaluation interrupted"), "{error}");
}

#[test]
fn with_timeout_runs_after_a_caught_interruption() -> mlua::Result<()> {
    let (result, _) = clean_up(|_| {}, |_| {})?;
    assert_eq!(result?, "returned");
    Ok(())
}

#[test]
fn what_arrives_before_or_inside_a_clean_up_with_timeout_still_counts() -> mlua::Result<()> {
    let request = |interrupt: &InterruptHandle| assert!(interrupt.request());
    let (result, ran) = clean_up(request, |_| {})?;
    assert_interrupted(&result);
    assert!(!ran);
    let (result, ran) = clean_up(|_| {}, request)?;
    assert_interrupted(&result);
    assert!(ran);
    // Caught inside, and the scope still does not return normally.
    let (result, ran) = clean_up(|_| {}, Host::caught)?;
    assert_interrupted(&result);
    assert!(ran);
    let (result, ran) = clean_up(|_| {}, |interrupt| assert!(interrupt.request_end()))?;
    assert_interrupted(&result);
    assert!(ran);
    Ok(())
}

#[test]
fn a_hosts_run_until_still_refuses_an_interrupted_operation() {
    let interrupt = InterruptHandle::default();
    let _ = interrupt.run(|| {
        Host::caught(&interrupt);
        let deadline = Instant::now() + Duration::from_secs(5);
        assert!(interrupt.run_until(deadline, || Ok(())).is_err());
        Ok(())
    });
}

#[test]
fn a_refused_poll_keeps_its_notification() -> mlua::Result<()> {
    let host = Host::new(
        r#"
local fs = require("@fino/fs")
local task = require("@fino/task")
local ctx, dir, request, state = ...
task.scope(ctx, function(scope)
    local watch = fs.watch(ctx, scope, dir)
    fs.write(ctx, `{dir}/changed`, "x")
    -- Time for the system to report the change before the request.
    local until_time = os.clock() + 0.5
    while os.clock() < until_time do end
    request()
    state.refused = not pcall(watch.poll)
    until_time = os.clock() + 10
    while not state.kept and os.clock() < until_time do
        state.kept = watch.poll()
    end
end)
"#,
    )?;
    let interrupt = host.interrupt.clone();
    let request = host.lua.create_function(move |_, ()| {
        assert!(interrupt.request());
        Ok(())
    })?;
    let state = host.lua.create_table()?;
    let dir = host.dir.path().to_str().unwrap();
    let _ = host
        .interrupt
        .run(|| host.script.call::<()>((&host.ctx, dir, request, &state)));
    assert!(state.raw_get::<bool>("refused")?);
    assert!(state.raw_get::<bool>("kept")?);
    Ok(())
}

#[test]
fn a_hosts_read_callback_is_not_called_for_an_unreceived_interruption() -> mlua::Result<()> {
    let lua = Lua::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let filesystem = fino::filesystem(&lua, move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(Vec::new())
    })?;
    let read: Function = filesystem.raw_get("read")?;
    let interrupt = InterruptHandle::default();
    let _ = interrupt.run(|| {
        assert!(interrupt.request());
        let error = read.call::<()>("file").unwrap_err();
        assert!(
            error.to_string().contains("evaluation interrupted"),
            "{error}"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        read.call::<()>("file")?;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        Ok(())
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let _ = interrupt.run_until(Instant::now() + Duration::from_millis(20), || {
        thread::sleep(Duration::from_millis(40));
        let error = read.call::<()>("file").unwrap_err();
        assert!(error.to_string().contains("deadline exceeded"), "{error}");
        Ok(())
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    Ok(())
}

#[test]
fn an_interruption_while_copy_dir_stages_leaves_the_destination() -> mlua::Result<()> {
    let dir = TempDir::new()?;
    let (source, destination) = (dir.path().join("source"), dir.path().join("destination"));
    fs::create_dir(&source)?;
    // Enough entries that the copy is still staging when the request arrives.
    for index in 0..4000 {
        fs::write(source.join(index.to_string()), "x")?;
    }
    fs::create_dir(&destination)?;
    fs::write(destination.join("old"), "kept")?;
    let lua = Lua::new();
    let filesystem = fino::disk_filesystem(&lua)?;
    let copy_dir: Function = filesystem.raw_get("copy_dir")?;
    let options = lua.create_table()?;
    options.raw_set("overwrite", true)?;
    let staged = {
        let parent = dir.path().to_owned();
        move || {
            fs::read_dir(&parent).unwrap().find_map(|entry| {
                let entry = entry.unwrap();
                let name = entry.file_name();
                name.to_string_lossy()
                    .starts_with(".fino-copy-dir-")
                    .then(|| entry.path())
            })
        }
    };
    let interrupt = InterruptHandle::default();
    let requester = thread::spawn({
        let (interrupt, staged) = (interrupt.clone(), staged.clone());
        move || {
            let start = Instant::now();
            // Until the staged copy holds an entry.
            while !staged().is_some_and(|path| {
                fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some())
            }) {
                assert!(start.elapsed() < Duration::from_secs(20), "no staging");
                thread::sleep(Duration::from_millis(1));
            }
            assert!(interrupt.request());
        }
    });
    let result = interrupt.run(|| {
        copy_dir.call::<()>((
            source.to_str().unwrap(),
            destination.to_str().unwrap(),
            &options,
        ))
    });
    requester.join().unwrap();
    let error = result.unwrap_err().to_string();
    assert!(error.contains("evaluation interrupted"), "{error}");
    let left: Vec<_> = fs::read_dir(&destination)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<io::Result<_>>()?;
    assert_eq!(left, ["old"]);
    assert_eq!(fs::read_to_string(destination.join("old"))?, "kept");
    assert_eq!(staged(), None);
    Ok(())
}

#[test]
fn a_bounded_clean_up_keeps_an_earlier_deadline_of_the_host() -> mlua::Result<()> {
    let host = Host::new(
        r#"
local task = require("@fino/task")
return function(ctx, state)
    state.short = task.with_timeout(ctx, 30, function() return "returned" end)
    task.with_timeout(ctx, 30, function()
        state.ran = true
        while true do end
    end)
end
"#,
    )?;
    host.interrupt.install_vm_hook(&host.lua);
    let script: Function = host.script.call(())?;
    let state = host.lua.create_table()?;
    let start = Instant::now();
    let mut result = None;
    let _ = host
        .interrupt
        .run_until(Instant::now() + Duration::from_millis(500), || {
            Host::caught(&host.interrupt);
            result = Some(script.call::<()>((&host.ctx, &state)));
            Ok(())
        });
    let error = result.unwrap().unwrap_err().to_string();
    assert!(error.contains("evaluation deadline exceeded"), "{error}");
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(state.raw_get::<String>("short")?, "returned");
    assert!(state.raw_get::<bool>("ran")?);
    Ok(())
}

/// A script that holds `lock`, waits for Ctrl-C and catches it.
const LOCK: &str = r#"-- fino: script
local ctx = ...
local fs = require("@fino/fs")
local process = require("@fino/process")
local task = require("@fino/task")
local function busy() while true do end end
fs.write(ctx, "lock", "")
pcall(function()
    fs.write(ctx, "ready", "")
    ctx.task.wait_until(ctx.task.now() + 30)
end)
"#;

struct Fino {
    child: Child,
    dir: TempDir,
}

impl Fino {
    fn start(body: &str) -> io::Result<Self> {
        let dir = TempDir::new()?;
        fs::write(dir.path().join("s.luau"), format!("{LOCK}{body}\n"))?;
        let output = |name| fs::File::create(dir.path().join(name));
        let mut command = Command::new(env!("CARGO_BIN_EXE_fino"));
        command
            .arg("s.luau")
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .stdout(output("stdout")?)
            .stderr(output("stderr")?);
        // A test run can have SIGINT ignored, and children inherit that.
        // SAFETY: `signal` is async-signal-safe.
        unsafe {
            command.pre_exec(|| {
                if libc::signal(libc::SIGINT, libc::SIG_DFL) == libc::SIG_ERR {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn()?;
        Ok(Self { child, dir })
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.dir.path().join(name)).unwrap_or_default()
    }

    fn report(&self) -> String {
        format!(
            "stdout:\n{}\nstderr:\n{}",
            self.read("stdout"),
            self.read("stderr")
        )
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "no {what}\n{}",
                self.report()
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn ctrl_c_at(&mut self, file: &str) {
        let path = self.dir.path().join(file);
        self.until(file, |_| path.exists());
        kill_process(Pid::from_child(&self.child), Signal::INT).unwrap();
    }

    fn status(&mut self) -> i32 {
        self.until("exit", |fino| fino.child.try_wait().unwrap().is_some());
        let status = self.child.wait().unwrap();
        status
            .code()
            .unwrap_or_else(|| panic!("ended by {status}\n{}", self.report()))
    }

    fn locked(&self) -> bool {
        self.dir.path().join("lock").exists()
    }
}

impl Drop for Fino {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Runs `body` after a caught Ctrl-C. It is to remove the lock and print
/// `cleaned`, and the status is then 130.
fn cleans_up(body: &str) -> io::Result<Fino> {
    let mut fino = Fino::start(body)?;
    fino.ctrl_c_at("ready");
    assert_eq!(fino.status(), 130, "{}", fino.report());
    assert!(fino.read("stdout").contains("cleaned"), "{}", fino.report());
    assert!(!fino.locked(), "{}", fino.report());
    Ok(fino)
}

#[test]
fn a_script_removes_its_lock_after_a_caught_ctrl_c() -> io::Result<()> {
    cleans_up(
        r#"task.scope(ctx, function(scope) fs.temp_dir(ctx, scope, ".") end)
fs.remove_file(ctx, "lock")
print("cleaned")"#,
    )?;
    Ok(())
}

#[test]
fn an_error_after_the_clean_up_is_printed() -> io::Result<()> {
    let mut fino = Fino::start("fs.remove_file(ctx, \"lock\")\nerror(\"backup failed\", 0)")?;
    fino.ctrl_c_at("ready");
    // The status of this error is #278's.
    assert_ne!(fino.status(), 0);
    assert!(
        fino.read("stderr").contains("backup failed"),
        "{}",
        fino.report()
    );
    assert!(!fino.locked(), "{}", fino.report());
    Ok(())
}

#[test]
fn with_timeout_bounds_the_clean_up() -> io::Result<()> {
    cleans_up(
        r#"task.with_timeout(ctx, 2, function() fs.remove_file(ctx, "lock") end)
print("cleaned")"#,
    )?;
    cleans_up(
        r#"print(pcall(task.with_timeout, ctx, 0.5, busy))
fs.remove_file(ctx, "lock")
print("cleaned")"#,
    )
    .map(|fino| {
        let stdout = fino.read("stdout");
        assert!(stdout.contains("evaluation deadline exceeded"), "{stdout}");
    })
}

#[test]
fn waits_and_programs_still_raise_in_a_bounded_clean_up() -> io::Result<()> {
    let fino = cleans_up(
        r#"task.with_timeout(ctx, 2, function()
    print("wait", pcall(ctx.task.wait_until, 1e9))
    print("run", pcall(process.run, ctx, {"true"}))
    fs.remove_file(ctx, "lock")
end)
print("cleaned")"#,
    )?;
    let stdout = fino.read("stdout");
    assert!(stdout.contains("wait\tfalse"), "{stdout}");
    assert!(stdout.contains("run\tfalse"), "{stdout}");
    Ok(())
}

#[test]
fn a_second_ctrl_c_ends_a_bounded_clean_up() -> io::Result<()> {
    let mut fino = Fino::start(
        r#"task.with_timeout(ctx, 30, function() fs.write(ctx, "cleaning", "") busy() end)
print("unexpected")"#,
    )?;
    fino.ctrl_c_at("ready");
    // Later than the time in which a second SIGINT is the first again.
    thread::sleep(Duration::from_millis(150));
    fino.ctrl_c_at("cleaning");
    assert_eq!(fino.status(), 130, "{}", fino.report());
    assert!(
        !fino.read("stdout").contains("unexpected"),
        "{}",
        fino.report()
    );
    Ok(())
}
