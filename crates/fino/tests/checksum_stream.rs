use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use fino::{
    Entry, InterruptHandle, Interrupted,
    mlua::{self, Lua, LuaString, Table},
};

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/checksum-stream")
        .join(name)
}

fn run_script(lua: &Lua, ctx: Table, name: &str, arg: &str) -> mlua::Result<()> {
    let Entry::Script(run) = fino::load_entry(lua, &example(name))? else {
        panic!("{name} should be a script");
    };
    run.call((ctx, lua.create_sequence_from([arg])?))
}

fn run_server(
    ready: mpsc::Sender<String>,
    interrupt: InterruptHandle,
    timeout: Duration,
) -> mlua::Result<()> {
    let lua = Lua::new();
    interrupt.install_vm_hook(&lua);
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    fino::install_http(&lua, &ctx)?;
    // The host supplies the config and changes the sampled bytes after the first read.
    let first = Cell::new(true);
    let fs = lua.create_table()?;
    fs.raw_set(
        "read",
        lua.create_function(move |lua, path: String| -> mlua::Result<LuaString> {
            match path.as_str() {
                "service.toml" => lua.create_string(b"file = 'artifact.bin'"),
                "artifact.bin" if first.replace(false) => lua.create_string(b""),
                "artifact.bin" => lua.create_string(b"abc"),
                _ => Err(mlua::Error::runtime("unexpected path")),
            }
        })?,
    )?;
    ctx.raw_set("fs", fs)?;
    let line =
        lua.create_function(move |_, url: String| ready.send(url).map_err(mlua::Error::external))?;
    ctx.raw_set("io", lua.create_table_from([("write-line", line)])?)?;
    let result = interrupt.run_until(Instant::now() + timeout, || {
        run_script(&lua, ctx, "server.luau", "service.toml")
    });
    let error = result.expect_err("host should stop the service");
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");

    Ok(())
}

#[test]
fn embedded_client_cancels_the_watch_before_requesting_a_fresh_checksum() -> mlua::Result<()> {
    let timeout = Duration::from_secs(8);
    let (ready, address) = mpsc::channel();
    let interrupt = InterruptHandle::default();
    let stop = interrupt.clone();
    let server = thread::spawn(move || run_server(ready, interrupt, timeout).unwrap());

    let url = address.recv_timeout(timeout).unwrap();
    let lua = Lua::new();
    let budget = InterruptHandle::default();
    budget.install_vm_hook(&lua);
    let ctx = fino::standard_context(&lua, budget.clone())?;
    fino::install_http(&lua, &ctx)?;
    // Probe the real watch reader immediately before the next native request.
    // A live reader returns nil or data. A released reader returns an empty string.
    lua.load(
        r#"
        local ctx = ...
        local start = ctx.http.request
        local watch = nil
        ctx.http = {request = function(owner, url, options)
            if watch then
                assert(watch.try_read() == "", "watch is still open at follow-up")
            end
            local connection = start(owner, url, options)
            watch = connection
            return connection
        end}
    "#,
    )
    .call::<()>(&ctx)?;
    let transcript = Rc::new(RefCell::new(Vec::new()));
    let lines = transcript.clone();
    let line = lua.create_function(move |_, line: String| {
        lines.borrow_mut().push(line);
        Ok(())
    })?;
    ctx.raw_set("io", lua.create_table_from([("write-line", line)])?)?;
    let result = budget.run_until(Instant::now() + timeout, || {
        run_script(&lua, ctx, "client.luau", &url)
    });
    stop.request();
    server.join().unwrap();
    result?;
    assert_eq!(
        *transcript.borrow(),
        [
            "watch 0 e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "watch 3 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "snapshot 3 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ]
    );
    Ok(())
}
