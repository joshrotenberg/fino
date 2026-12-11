use std::{
    cell::{Cell, RefCell},
    io::{self, Cursor},
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use fino::{
    Entry, InterruptHandle, Interrupted,
    mlua::{self, Lua, Table},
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
    // Deliver an already-abandoned exchange immediately after the real watch.
    // Subsequent accepts still come from the same loopback listener.
    lua.load(r#"
        local ctx = ...
        local listen = ctx.http.listen
        ctx.http = {listen = function(...)
            local listener = listen(...)
            local afterWatch = false
            return {
                url = listener.url,
                close = listener.close,
                poll_accept = function()
                    if afterWatch then
                        afterWatch = false
                        return {method = "GET", target = "/snapshot", headers = {}, body = "",
                            respond = function()
                                error("@fino/http: closed: HTTP peer disconnected before the response", 0)
                            end}
                    end
                    local exchange = listener.poll_accept()
                    afterWatch = exchange ~= nil and exchange.target == "/watch"
                    return exchange
                end,
            }
        end}
    "#).call::<()>(&ctx)?;
    // The host supplies the config and changes the sampled bytes after the first read.
    let first = Cell::new(true);
    let fs = fino::filesystem(&lua, |path| match path {
        "service.toml" => Ok(b"file = 'artifact.bin'".to_vec()),
        _ => Err(io::Error::other("unexpected unbounded read")),
    })?;
    fs.raw_set(
        "read_bounded",
        fino::bounded_file_reader(&lua, move |path| {
            assert_eq!(path, "artifact.bin");
            Ok(Cursor::new(if first.replace(false) {
                b"".as_slice()
            } else {
                b"abc"
            }))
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
        address.try_iter().collect::<Vec<_>>(),
        ["peer disconnected before response"]
    );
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

#[test]
fn interrupted_sample_propagates_before_http_headers_are_sent() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    let cancel = interrupt.clone();
    let interrupted_read = lua.create_function(move |_, ()| {
        assert!(cancel.request());
        cancel.check()
    })?;
    lua.load(
        r#"
        local ctx, interruptedRead = ...
        ctx.fs = {read = function(path)
            if path == "service.toml" then return "file = 'sample'" end
            error("unexpected unbounded read")
        end, read_bounded = function(path, limit)
            assert(path == "sample" and limit == 16 * 1024 * 1024)
            return interruptedRead()
        end}
        ctx.io = {["write-line"] = function() end}
        ctx.http = {listen = function()
            return {url = "http://127.0.0.1:1", poll_accept = function()
                return {method = "GET", target = "/snapshot", headers = {}, body = "",
                    respond = function() error("interrupted sample sent headers") end}
            end}
        end}
    "#,
    )
    .call::<()>((&ctx, interrupted_read))?;
    // Exercise the native checkpoint without a VM hook delivering cancellation first.
    let error = interrupt
        .run_until(Instant::now() + Duration::from_secs(2), || {
            run_script(&lua, ctx, "server.luau", "service.toml")
        })
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    Ok(())
}
