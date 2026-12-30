use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use mlua::{Function, Lua, Table};

#[path = "fixtures/native_execution.rs"]
mod native_execution;

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there. `-i` and `-e` runs write LF everywhere,
/// so compare their output exactly.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/line-total")
}

fn copy_example(dest: &Path) {
    for entry in fs::read_dir(example()).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), dest.join(entry.file_name())).unwrap();
    }
}

fn fino(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("start fino")
}

fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// The stdout of a run whose output a script wrote with `print`.
fn printed(output: Output) -> String {
    String::from_utf8(lf(success(output).as_bytes())).unwrap()
}

#[test]
fn cli_runs_the_default_and_selected_exports() {
    let dir = example();
    assert_eq!(
        printed(fino(&dir, &["main.luau", "coffee"])),
        "coffee 18.00\n"
    );
    assert_eq!(
        printed(fino(
            &dir,
            &["task", "main.luau", "echo-args", "--help", "--"]
        )),
        "--help|--\n"
    );

    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("main.luau"), "return { tasks = 1 }").unwrap();
    let output = fino(temp.path(), &["task", "main.luau", "report"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("main.luau: expected a tasks table"),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn entry_symlinks_resolve_imports_relative_to_the_target() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let actual = dir.join("actual");
    fs::create_dir(&actual).unwrap();
    copy_example(&actual);
    std::os::unix::fs::symlink("actual/main.luau", dir.join("linked.luau")).unwrap();
    fs::write(dir.join("rows.luau"), "error('used the wrong import')").unwrap();
    assert_eq!(success(fino(dir, &["check", "linked.luau"])), "");
    assert_eq!(printed(fino(dir, &["linked.luau"])), "tea 18.00\n");
}

#[test]
fn rust_can_reuse_the_exported_function_on_its_own_row() -> mlua::Result<()> {
    let lua = Lua::new();
    let module = fino::load_module(&lua, &example().join("main.luau"))?;
    let refresh: Function = module.get("refresh")?;
    let rawequal: Function = lua.globals().get("rawequal")?;
    let row = lua.create_table()?;
    row.set("label", "tea")?;
    row.set("price", 5)?;
    row.set("total", 0)?;
    for (quantity, expected_total) in [(4, 18), (6, 27)] {
        row.set("quantity", quantity)?;
        let result: Table = refresh.call(row.clone())?;
        assert!(rawequal.call::<bool>((row.clone(), result))?);
        assert_eq!(row.get::<i64>("total")?, expected_total);
    }
    Ok(())
}

#[test]
fn row_helper_obeys_the_embedding_hosts_native_setting() -> mlua::Result<()> {
    use mlua::{chunk::Compiler, ffi};
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    copy_example(dir);
    let path = dir.join("rows.luau");
    // Capture the probe as a local so the measurement itself needs no global
    // lookup in the measured function.
    let source = fs::read_to_string(&path)?
        .replace(
            "local function discount",
            "local probe = native_probe\nlocal function discount",
        )
        .replace(
            "    row.total =",
            "    row.before = probe()\n    row.total =",
        )
        .replace("    return row", "    row.after = probe()\n    return row");
    fs::write(path, source)?;

    // SAFETY: this host/architecture query takes no VM pointers.
    let supported = unsafe { ffi::luau_codegen_supported() != 0 };
    for enabled in [false, true] {
        let lua = Lua::new();
        lua.enable_jit(enabled);
        lua.set_compiler(Compiler::new().set_type_info_level(1));
        // SAFETY: the callback matches the Luau C ABI and pushes one result.
        let probe = unsafe { lua.create_c_function(native_execution::executing_native) }?;
        lua.globals().set("native_probe", probe)?;
        let exports = fino::load_module(&lua, &dir.join("main.luau"))?;
        let row = lua.create_table_from([("quantity", 4), ("price", 5), ("total", 0)])?;
        let result = exports.get::<Function>("refresh")?.call::<Table>(&row)?;
        assert_eq!(result.to_pointer(), row.to_pointer());
        assert_eq!(result.get::<f64>("total")?, 18.0);
        assert_eq!(
            result.get::<Option<bool>>("before")?,
            Some(enabled && supported)
        );
        assert_eq!(
            result.get::<Option<bool>>("after")?,
            Some(enabled && supported)
        );
    }
    Ok(())
}

#[test]
fn checker_points_to_the_bad_argument_in_the_imported_module() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    copy_example(dir);
    fs::write(
        dir.join("caller.luau"),
        "--!strict\nreturn require('./main')\n",
    )
    .unwrap();
    let path = dir.join("main.luau");
    let invalid = fs::read_to_string(&path)
        .unwrap()
        .replace("rows.discount(10", "rows.discount(\"ten\"");
    fs::write(path, &invalid).unwrap();
    for entry in ["main.luau", "caller.luau"] {
        let output = fino(dir, &["check", entry]);
        assert!(!output.status.success(), "{output:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("main.luau:6:26:"), "{error}");
        assert!(
            error.contains("return rows.discount(\"ten\", row)"),
            "{error}"
        );
        assert!(error.contains("number"), "{error}");
    }
}

#[test]
fn strict_luau_checks_an_exported_row_and_its_mapped_numbers() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/type-exports");
    for file in ["rows.luau", "caller.luau"] {
        fs::copy(example.join(file), dir.join(file)).unwrap();
    }
    let caller = dir.join("caller.luau");
    let source = fs::read_to_string(&caller).unwrap();

    assert_eq!(success(fino(dir, &["check", "caller.luau"])), "");
    assert_eq!(printed(fino(dir, &["caller.luau"])), "12, 14\n");

    let as_string = source.replace("local first: number", "local first: string");
    assert_ne!(as_string, source);
    fs::write(&caller, as_string).unwrap();
    let rejected = fino(dir, &["check", "caller.luau"]);
    assert!(!rejected.status.success(), "{rejected:?}");
    let diagnostic = String::from_utf8(rejected.stderr).unwrap();
    assert_eq!(diagnostic.matches("TypeError:").count(), 1, "{diagnostic}");
    assert!(
        diagnostic
            .contains("caller.luau:6:23: TypeError: Expected this to be 'string', but got 'number"),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("local first: string = totals[1]\n                      ^"),
        "{diagnostic}"
    );

    let bad_row = source.replace("price = 3", "price = \"three\"");
    assert_ne!(bad_row, source);
    fs::write(&caller, bad_row).unwrap();
    let rejected = fino(dir, &["check", "caller.luau"]);
    assert!(!rejected.status.success(), "{rejected:?}");
    let diagnostic = String::from_utf8(rejected.stderr).unwrap();
    assert!(
        diagnostic.contains(
            "caller.luau:4:35: TypeError: Expected this to be 'number', but got 'string'"
        ),
        "{diagnostic}"
    );
}

#[test]
fn handwritten_imports_keep_their_type_checking_modes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let entry = dir.join("main.luau");
    let handwritten = "local function price(row) return row.price end\n\
        return { inferred = price(false), known = math.sin(false) }\n";
    for extension in ["lua", "luau"] {
        let name = format!("probe.{extension}");
        fs::write(
            &entry,
            format!("return {{main = function() return require(\"./{name}\") end}}"),
        )
        .unwrap();
        for (header, line, inferred, known) in [
            ("--!strict\n", 3, true, true),
            ("--!nonstrict\n", 3, false, true),
            ("--!nocheck\n", 3, false, false),
            ("", 2, false, true),
        ] {
            fs::write(dir.join(&name), format!("{header}{handwritten}")).unwrap();
            let output = fino(dir, &["check", "main.luau"]);
            assert!(output.stdout.is_empty(), "{output:?}");
            let diagnostic = String::from_utf8(output.stderr).unwrap();
            assert_eq!(output.status.success(), !known && !inferred, "{diagnostic}");
            assert_eq!(
                diagnostic.matches("TypeError:").count(),
                usize::from(inferred) + usize::from(known),
                "{name} with {header:?}: {diagnostic}"
            );
            assert_eq!(
                diagnostic.contains(&format!("{name}:{line}:27: TypeError:")),
                inferred,
                "{diagnostic}"
            );
            assert_eq!(
                diagnostic.contains(&format!("{name}:{line}:52: TypeError:")),
                known,
                "{diagnostic}"
            );
        }
    }
}

#[test]
fn untyped_lua_rows_are_validated_before_mapping() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/type-exports");
    assert_eq!(success(fino(&dir, &["check", "from-lua.luau"])), "");
    assert_eq!(printed(fino(&dir, &["from-lua.luau"])), "12\n");
    for (case, line, message) in [
        ("bad-price", 9, "row.price must be a number"),
        ("missing-quantity", 10, "row.quantity must be a number"),
        ("not-a-table", 6, "row must be a table"),
        ("virtual-price", 9, "row.price must be a number"),
    ] {
        let output = fino(&dir, &["from-lua.luau", case]);
        assert!(!output.status.success(), "{case}: {output:?}");
        assert!(output.stdout.is_empty(), "{case}: {output:?}");
        let diagnostic = String::from_utf8(output.stderr).unwrap();
        assert!(
            diagnostic.contains(&format!("from-lua.luau:{line}: {message}")),
            "{case}: {diagnostic}"
        );
        assert!(
            !diagnostic.contains("@fino/array.luau"),
            "{case}: {diagnostic}"
        );
    }
}

#[test]
fn runtime_errors_report_authored_luau_lines() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().canonicalize()?;
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/type-exports");
    for file in ["rows.luau", "runtime-error.luau"] {
        fs::copy(example.join(file), dir.join(file))?;
    }
    let rows = dir.join("rows.luau");
    let caller = dir.join("runtime-error.luau");
    assert_eq!(success(fino(&dir, &["check", "runtime-error.luau"])), "");

    let assert_trace = |trace: &str, rows: &Path, caller: &Path| {
        let rows = rows.display();
        let caller = caller.display();
        let frames = [
            format!("{rows}:9: quantity must be non-negative"),
            format!("{rows}:9: in function <{rows}:7>"),
            "@fino/array.luau:10: in function 'map'".to_owned(),
            format!("{rows}:7: in function 'totals'"),
            format!("{caller}:5: in function 'mapRow'"),
            format!("{caller}:11: in function 'main'"),
        ];
        let mut remaining = trace;
        for frame in frames {
            remaining = remaining
                .split_once(&frame)
                .unwrap_or_else(|| panic!("missing or out-of-order {frame:?}\n{trace}"))
                .1;
        }
        assert!(!trace.contains("[fino "), "{trace}");
    };

    let output = fino(&dir, &["runtime-error.luau"]);
    assert!(!output.status.success(), "{output:?}");
    assert_trace(&String::from_utf8(output.stderr).unwrap(), &rows, &caller);

    let lua = Lua::new();
    let main: Function = fino::load_module(&lua, &caller)?.raw_get("main")?;
    let error = main.call::<()>(()).unwrap_err();
    assert!(matches!(error, mlua::Error::RuntimeError(_)));
    assert_trace(&error.to_string(), &rows, &caller);

    let bundles = [false, true].map(|bytecode| fino::bundle::build(&caller, bytecode).unwrap());
    temp.close()?;
    for bundle in bundles {
        let lua = Lua::new();
        // SAFETY: This runner built the unmodified payload directly above.
        let app = unsafe { fino::bundle::load(&lua, &bundle.payload)? };
        let main: Function = app.exports.raw_get("main")?;
        let error = main.call::<()>(()).unwrap_err();
        assert_trace(
            &error.to_string(),
            Path::new("rows.luau"),
            Path::new("runtime-error.luau"),
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn check_skips_entry_initializers_and_runtime_processes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    copy_example(dir);
    fs::write(
        dir.join("tool.luau"),
        r#"print("initializing tool")
local entry = require("./main")
return {main = function(ctx)
    entry.tasks["exit-code"](ctx, {"/usr/bin/touch", "ran"})
end}"#,
    )
    .unwrap();
    let marker = dir.join("ran");
    assert_eq!(success(fino(dir, &["check", "tool.luau"])), "");
    assert!(!marker.exists(), "checking ran the task's process");
    assert_eq!(printed(fino(dir, &["tool.luau"])), "initializing tool\n0\n");
    assert!(
        marker.is_file(),
        "running the same entry should launch its process"
    );
}
