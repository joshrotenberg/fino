use std::{
    env, fs,
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use fino::{
    InterruptHandle, Interrupted,
    mlua::{self, Function, Lua, chunk::Compiler, ffi},
};
use serde_json::{Value, json};

#[path = "fixtures/native_execution.rs"]
mod native_execution;

/// Luau's native print and the piped REPL write through text-mode stdout,
/// which ends lines with CRLF on Windows (#213). Compare against LF there.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

const ITERATIONS: i64 = 1_000_000;
const EXPECTED_SUM: i64 = ITERATIONS * (ITERATIONS + 1);

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

fn median(times: &mut [Duration]) -> f64 {
    times.sort_unstable();
    milliseconds(times[times.len() / 2])
}

fn startup(root: &Path) -> Value {
    let sample = || {
        let start = Instant::now();
        let output = Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(root)
            .stdin(Stdio::null())
            .args(["--lang", "luau", "-e", "return 7"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(lf(&output.stdout), b"7\n");
        start.elapsed()
    };
    let first = milliseconds(sample());
    let mut rest = [Duration::ZERO; 15];
    rest.fill_with(sample);
    json!({"first_ms": first, "warm_median_ms": median(&mut rest), "warm_samples": rest.len()})
}

fn codegen(root: &Path) -> mlua::Result<Value> {
    let path = root.join("numeric.luau");
    fs::write(
        &path,
        r#"--!strict
local probe = native_probe
@native
local function compute(count: number): (number, boolean, boolean)
    local before = probe()
    local total = 0
    for i = 1, count do
        total += i * 2
    end
    return total, before, probe()
end
return {compute = compute}
"#,
    )?;
    // SAFETY: this query needs no VM pointer and has no side effects.
    let supported = unsafe { ffi::luau_codegen_supported() != 0 };
    let sample = |enabled: bool| -> mlua::Result<Value> {
        let lua = Lua::new();
        lua.enable_jit(enabled);
        lua.set_compiler(Compiler::new().set_type_info_level(1));
        // SAFETY: the helper uses the C calling convention and pushes one Boolean.
        let probe = unsafe { lua.create_c_function(native_execution::executing_native) }?;
        lua.globals().raw_set("native_probe", probe)?;
        let compute: Function = fino::load_module(&lua, &path)?.raw_get("compute")?;
        let mut times = [Duration::ZERO; 9];
        for elapsed in &mut times {
            let start = Instant::now();
            let (total, before, after): (i64, bool, bool) = compute.call(ITERATIONS)?;
            *elapsed = start.elapsed();
            assert_eq!(total, EXPECTED_SUM);
            assert_eq!(
                (before, after),
                (enabled && supported, enabled && supported)
            );
        }
        Ok(json!({"median_ms": median(&mut times), "native_observed": enabled && supported}))
    };
    Ok(json!({
        "supported": supported,
        "iterations_per_call": ITERATIONS,
        "samples_per_mode": 9,
        "interpreter": sample(false)?,
        "codegen_enabled": sample(true)?,
    }))
}

fn cancellation(native: bool) -> mlua::Result<Value> {
    let lua = Lua::new();
    lua.enable_jit(native);
    lua.set_compiler(Compiler::new().set_type_info_level(1));
    // SAFETY: the helper uses the C calling convention and pushes one Boolean.
    let probe = unsafe { lua.create_c_function(native_execution::executing_native) }?;
    lua.globals().raw_set("native_probe", probe)?;
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let (entered, ready) = mpsc::channel();
    lua.globals().raw_set(
        "entered",
        lua.create_function(move |_, executing: bool| {
            entered.send(executing).map_err(mlua::Error::external)
        })?,
    )?;
    let evaluate: Function = lua
        .load(
            r#"
local probe, entered = native_probe, entered
@native
local function busy(count: number): number
    entered(probe())
    local total = 0
    for i = 1, count do
        total += i
    end
    return total
end
return busy
"#,
        )
        .eval()?;
    let requester = interrupt.clone();
    let controller = thread::spawn(move || {
        let observed_native = ready.recv_timeout(Duration::from_secs(3)).unwrap();
        // Give the evaluator time to enter the numeric loop after the callback.
        thread::sleep(Duration::from_millis(5));
        let requested = Instant::now();
        assert!(
            requester.request(),
            "the Lua VM must have an active operation"
        );
        (requested, observed_native)
    });
    // The finite loop keeps a failed probe bounded. It has no calls in its body.
    let result = interrupt.run(|| evaluate.call::<f64>(1_000_000_000));
    let stopped = Instant::now();
    let (requested, observed_native) = controller.join().unwrap();
    assert_eq!(observed_native, native);
    let error = result.expect_err("evaluation should have been interrupted");
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    assert_eq!(interrupt.run(|| lua.load("return 7").eval::<i64>())?, 7);
    Ok(
        json!({"native_observed": observed_native, "request_to_result_ms": milliseconds(stopped - requested)}),
    )
}

fn diagnostics(root: &Path) -> Value {
    let path = root.join("bad.luau");
    fs::write(&path, "--!strict\nlocal s: string = 42\nreturn s\n").unwrap();
    let api = fino::check_file(&path).expect_err("invalid strict source should fail");
    let cli = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg("check")
        .arg(&path)
        .env("PATH", "")
        .output()
        .unwrap();
    assert_eq!(cli.status.code(), Some(1), "{cli:?}");
    assert_eq!(
        String::from_utf8(cli.stderr)
            .unwrap()
            .replace("\r\n", "\n")
            .trim_end(),
        api
    );
    assert!(
        api.contains("bad.luau:2:19:") && api.contains("local s: string = 42"),
        "{api}"
    );
    json!({"exit_code": 1, "line": 2, "column": 19, "cli_matches_embedded": true})
}

#[test]
fn qualify_runtime() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let expected_target = env::var("FINO_QUALIFICATION_TARGET").ok();
    if let Some(expected) = &expected_target {
        assert_eq!(
            format!("{}-{}", env::consts::OS, env::consts::ARCH),
            *expected
        );
    }
    let mut report = json!({
        "os": env::consts::OS,
        "arch": env::consts::ARCH,
    });
    let save = |report: &Value| -> std::io::Result<()> {
        if let Some(path) = env::var_os("FINO_QUALIFICATION_REPORT") {
            fs::write(path, serde_json::to_string_pretty(report)?)?;
        }
        Ok(())
    };
    report["startup"] = startup(temp.path());
    save(&report)?;
    report["codegen"] = codegen(temp.path())?;
    save(&report)?;
    let supported = report["codegen"]["supported"] == true;
    if expected_target.is_some() {
        assert!(
            supported,
            "Luau native codegen must be available on this runner"
        );
    }
    report["cancellation"] = json!({"interpreter": cancellation(false)?});
    save(&report)?;
    if supported {
        report["cancellation"]["native"] = cancellation(true)?;
        save(&report)?;
    }
    report["diagnostics"] = diagnostics(temp.path());
    save(&report)?;
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    Ok(())
}
