use std::{
    cell::Cell,
    fs::{self, File},
    io::{self, Read},
    path::Path,
    process::Command,
    rc::Rc,
};

use fino::mlua::{self, Lua};
use sha2::{Digest, Sha256};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/read-bounded.luau"
);
const LIMIT: usize = 16 * 1024 * 1024;

#[test]
fn exact_limit_and_oversize_inputs_through_cli_and_embedded_disk() -> mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let exact = dir.path().join("exact");
    let over = dir.path().join("over");
    let huge = dir.path().join("large");
    let empty = dir.path().join("empty");
    let binary = [0, 255, 13, 10].repeat(LIMIT / 4);
    fs::write(&exact, &binary)?;
    File::create(&over)?.set_len(LIMIT as u64 + 1)?;
    File::create(&huge)?.set_len(128 * 1024 * 1024)?;
    fs::write(&empty, [])?;
    let digest = format!("{:x}", Sha256::digest(binary));
    let args = [
        exact.to_str().unwrap(),
        over.to_str().unwrap(),
        huge.to_str().unwrap(),
        empty.to_str().unwrap(),
        &digest,
    ];

    let cli = env!("CARGO_BIN_EXE_fino");
    let checked = Command::new(cli).args(["check", FIXTURE]).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let output = Command::new(cli).arg(FIXTURE).args(args).output()?;
    assert!(output.status.success(), "{output:?}");

    let lua = Lua::new();
    let ctx = lua.create_table_from([("fs", fino::disk_filesystem(&lua)?)])?;
    let fino::Entry::Script(script) = fino::load_entry(&lua, Path::new(FIXTURE))? else {
        panic!("expected a strict Luau fixture");
    };
    script.call((ctx, lua.create_sequence_from(args)?))
}

#[test]
fn embedded_reader_rejects_growth_after_open_and_stops_after_the_extra_byte() -> mlua::Result<()> {
    struct GrowingFile {
        file: File,
        append: Option<File>,
        consumed: Rc<Cell<usize>>,
    }
    impl Read for GrowingFile {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let count = self.file.read(buf)?;
            self.consumed.set(self.consumed.get() + count);
            if let Some(append) = self.append.take() {
                assert_eq!(count, 3);
                append.set_len(128 * 1024 * 1024)?;
            }
            Ok(count)
        }
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("growing");
    fs::write(&path, [0, 1, 255])?;
    let consumed = Rc::new(Cell::new(0));
    let observed = consumed.clone();
    let lua = Lua::new();
    let bounded = fino::bounded_file_reader(&lua, move |path| {
        Ok(GrowingFile {
            file: File::open(path)?,
            append: Some(File::options().write(true).open(path)?),
            consumed: observed.clone(),
        })
    })?;
    let error = bounded
        .call::<mlua::LuaString>((path.to_str().unwrap(), 3))
        .unwrap_err();
    assert!(
        error.to_string().contains("input exceeds 3 bytes"),
        "{error}"
    );
    assert_eq!(consumed.get(), 4);
    Ok(())
}

#[test]
fn invalid_limits_fail_before_the_opener_and_large_limits_allow_small_inputs() -> mlua::Result<()> {
    let lua = Lua::new();
    let opens = Rc::new(Cell::new(0));
    let observed = opens.clone();
    let read = fino::bounded_file_reader(&lua, move |_| {
        observed.set(observed.get() + 1);
        Ok(io::Cursor::new(b"x"))
    })?;
    lua.load(
        r#"
        local read = ...
        for _, limit in {-1, 0.5, math.huge, -math.huge, 0/0, 2^53, "4", true} do
            assert(not pcall(read, "input", limit))
        end
        assert(not pcall(read, "input"))
        assert(not pcall(read, false, 1))
    "#,
    )
    .call::<()>(&read)?;
    assert_eq!(opens.get(), 0);
    #[cfg(target_pointer_width = "64")]
    assert_eq!(read.call::<String>(("input", (1_u64 << 53) - 1))?, "x");
    Ok(())
}

#[test]
fn cancellation_during_the_overflow_probe_remains_typed() -> mlua::Result<()> {
    struct InterruptOnRead(fino::InterruptHandle);
    impl Read for InterruptOnRead {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            assert_eq!(buffer.len(), 1);
            buffer[0] = 0;
            assert!(self.0.request());
            Ok(1)
        }
    }

    let lua = Lua::new();
    let interrupt = fino::InterruptHandle::default();
    let stop = interrupt.clone();
    let read = fino::bounded_file_reader(&lua, move |_| Ok(InterruptOnRead(stop.clone())))?;
    interrupt
        .run(|| {
            let error = read.call::<mlua::LuaString>(("source", 0)).unwrap_err();
            assert!(
                error.downcast_ref::<fino::Interrupted>().is_some(),
                "{error}"
            );
            Err::<(), _>(error)
        })
        .unwrap_err();
    Ok(())
}

#[cfg(unix)]
#[test]
fn cli_refuses_a_growing_stream_before_its_writer_closes() -> io::Result<()> {
    use std::{
        io::Write,
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };
    let (input, mut writer) = io::pipe()?;
    writer.write_all(b"abc")?;
    let source = r#"local ctx = ...; local ok, err = pcall(ctx.fs.read_bounded, "/dev/stdin", 3)
        assert(not ok and string.find(tostring(err), "input exceeds 3 bytes", 1, true))"#;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["-e", source])
        .stdin(input.try_clone()?)
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(6);
    while rustix::io::ioctl_fionread(&input)? != 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    let drained = rustix::io::ioctl_fionread(&input)? == 0;
    writer.write_all(b"x")?;
    while child.try_wait()?.is_none() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    let settled = child.try_wait()?.is_some();
    drop(writer);
    if !settled {
        child.kill()?;
    }
    let output = child.wait_with_output()?;
    assert!(drained && settled && output.status.success(), "{output:?}");
    Ok(())
}
