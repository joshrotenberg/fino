use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use mlua::{Function, Lua, Table};

#[path = "fixtures/native_execution.rs"]
mod native_execution;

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

#[test]
fn cli_runs_the_default_and_selected_exports() {
    let dir = example();
    assert_eq!(
        success(fino(&dir, &["main.clj", "coffee"])),
        "coffee 18.00\n"
    );
    assert_eq!(
        success(fino(
            &dir,
            &["task", "main.clj", "echo-args", "--help", "--"]
        )),
        "--help|--\n"
    );
}

#[test]
fn language_guide_example_checks_and_runs() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/language");
    assert_eq!(success(fino(&dir, &["check", "main.clj"])), "");
    assert_eq!(
        success(fino(&dir, &["main.clj"])),
        "tea total 20\nmatch 7..9\npacked nils 2\n"
    );
}

#[cfg(unix)]
#[test]
fn emit_uses_the_same_import_root_as_check_and_run_for_symlinked_entries() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let real = dir.join("actual");
    fs::create_dir(&real).unwrap();
    copy_example(&real);
    std::os::unix::fs::symlink("actual/main.clj", dir.join("linked.clj")).unwrap();
    fs::write(dir.join("flow.clj"), "(error \"wrong macro module\")").unwrap();
    let direct = success(fino(dir, &["emit", "actual/main.clj"]));
    assert_eq!(success(fino(dir, &["emit", "linked.clj"])), direct);
    assert_eq!(success(fino(dir, &["check", "linked.clj"])), "");
    assert_eq!(success(fino(dir, &["linked.clj"])), "tea 18.00\n");
}

#[test]
fn emitted_line_total_runs_with_only_its_luau_dependencies() {
    let source = example();
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for module in ["host.luau", "rows.luau"] {
        fs::copy(source.join(module), dir.join(module)).unwrap();
    }
    let emitted = success(fino(&source, &["emit", "main.clj"]));
    fs::write(dir.join("main.luau"), emitted).unwrap();

    assert_eq!(success(fino(dir, &["check", "main.luau"])), "");
    let expected = success(fino(&source, &["main.clj", "coffee"]));
    assert_eq!(success(fino(dir, &["main.luau", "coffee"])), expected);
}

#[test]
fn thread_last_matches_hand_expansion_for_effects_and_multiple_returns() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    copy_example(dir);
    let program = |sum: &str, search: &str| {
        format!(
            r#"(defn observe [^string label ^number n] (print label) n)
(defn add [^number a ^number b] (+ a b))
{{:main (fn [_ctx _args]
         (print {sum})
         (let [positions {search}]
           (print (str positions.n "/" (get positions 1) "/" (get positions 2)))))}}
"#
        )
    };
    let threaded = program(
        r#"(->> (observe "input" 3) (add (observe "stage" 4)))"#,
        r#"(->> (string.find "hello world" "world") table.pack)"#,
    );
    let nested = program(
        r#"(add (observe "stage" 4) (observe "input" 3))"#,
        r#"(table.pack (string.find "hello world" "world"))"#,
    );
    fs::write(dir.join("nested.clj"), nested).unwrap();
    fs::write(
        dir.join("thread.clj"),
        format!("(require-macros \"./flow\" [->>])\n{threaded}"),
    )
    .unwrap();
    let emitted = success(fino(dir, &["emit", "thread.clj"]));
    fs::write(dir.join("thread.luau"), emitted).unwrap();
    for entry in ["nested.clj", "thread.clj", "thread.luau"] {
        assert_eq!(success(fino(dir, &["check", entry])), "");
        assert_eq!(
            success(fino(dir, &[entry])),
            "stage\ninput\n7\n2/7/11\n",
            "{entry}"
        );
    }
}

fn check_conformance(name: &str, companions: &[&str], expected: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformance");
    let temp = tempfile::tempdir().unwrap();
    let source = format!("{name}.clj");
    let output = format!("{name}.luau");
    let emitted = success(fino(&dir, &["emit", &source]));
    fs::write(temp.path().join(&output), emitted).unwrap();
    for companion in companions {
        if let Some(stem) = companion.strip_suffix(".clj") {
            let emitted = success(fino(&dir, &["emit", companion]));
            fs::write(temp.path().join(format!("{stem}.luau")), emitted).unwrap();
        } else {
            fs::copy(dir.join(companion), temp.path().join(companion)).unwrap();
        }
    }

    for path in [dir.join(source), temp.path().join(output)] {
        let entry = path.to_str().unwrap();
        assert_eq!(success(fino(temp.path(), &["check", entry])), "");
        assert_eq!(success(fino(temp.path(), &[entry])), expected, "{entry}");
    }
}

#[test]
fn thread_last_conformance_checks_nested_effect_order() {
    check_conformance(
        "thread-last",
        &[],
        "outer-first outer-second inner-arg input subtract double scale\n49\n",
    );
}

#[test]
fn let_destructuring_conformance_checks_single_evaluation_and_field_access() {
    check_conformance(
        "let-destructuring",
        &["row-fields.luau"],
        "row reads 1\ntea total 20\n",
    );
}

#[test]
fn multiple_returns_conformance_checks_single_and_expanding_positions() {
    check_conformance("multiple-returns", &[], "multiple returns passed\n");
}

#[test]
fn control_flow_conformance_checks_truthiness_branches_and_loops() {
    check_conformance("control-flow", &[], "control flow passed\n");
}

#[test]
fn declarations_conformance_checks_module_values_and_exported_types() {
    check_conformance(
        "declarations",
        &["declarations-module.clj", "declarations-luau.luau"],
        "typed module total 21\n",
    );
}

#[test]
fn macro_expansion_conformance_checks_hygiene_and_nested_expansion() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformance");
    for entry in ["macro-tools/transform.clj", "macro-tools/helper.clj"] {
        assert_eq!(success(fino(&dir, &["check", entry])), "", "{entry}");
    }
    check_conformance("macro-expansion", &[], "hygienic sums 28 41, reads 2\n");
}

#[test]
fn macro_diagnostics_keep_authored_locations() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformance");
    let bad_argument = fino(&dir, &["check", "macro-expansion-bad-argument.clj"]);
    assert!(!bad_argument.status.success(), "{bad_argument:?}");
    let diagnostic = String::from_utf8(bad_argument.stderr).unwrap();
    assert!(
        diagnostic.contains("macro-expansion-bad-argument.clj:3:38: TypeError:"),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains(&format!(
            "(let [result (twice-plus 4 (math.abs \"bad\"))]\n{}^^^^^",
            " ".repeat(37),
        )),
        "{diagnostic}"
    );

    let bad_arity = fino(&dir, &["emit", "macro-expansion-bad-arity.clj"]);
    assert!(!bad_arity.status.success(), "{bad_arity:?}");
    let diagnostic = String::from_utf8(bad_arity.stderr).unwrap();
    assert!(
        diagnostic.contains("macro-expansion-bad-arity.clj:3:14: expanding twice-plus:"),
        "{diagnostic}"
    );
    assert!(
        diagnostic
            .contains("macro-tools/transform.clj:4: twice-plus expects a value and an addend"),
        "{diagnostic}"
    );
}

#[test]
fn rust_can_reuse_the_exported_function_on_its_own_row() -> mlua::Result<()> {
    let lua = Lua::new();
    let module = fino::load_module(&lua, &example().join("main.clj"))?;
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
        let exports = fino::load_module(&lua, &dir.join("main.clj"))?;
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
fn checker_highlights_bad_arguments_and_fields_in_their_source_language() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    copy_example(dir);
    fs::write(
        dir.join("caller.luau"),
        "--!strict\nreturn require('./main')\n",
    )
    .unwrap();
    let path = dir.join("main.clj");
    let source = fs::read_to_string(&path).unwrap();

    for (valid, invalid, highlight) in [
        ("rows.discount 10", "rows.discount \"ten\"", "\"ten\""),
        ("result.status", "result.stauts", "result.stauts"),
    ] {
        let changed = source.replace(valid, invalid);
        fs::write(&path, &changed).unwrap();
        let emitted = success(fino(dir, &["emit", "main.clj"]));
        fs::write(dir.join("expanded.luau"), &emitted).unwrap();

        // Fino retains the token extent. A standalone Luau file has the
        // analyzer's start position in its own source.
        for (entry, reported_file, code, width) in [
            ("main.clj", "main.clj", &changed, highlight.len()),
            ("caller.luau", "main.clj", &changed, highlight.len()),
            ("expanded.luau", "expanded.luau", &emitted, 1),
        ] {
            let (index, line) = code
                .lines()
                .enumerate()
                .find(|(_, line)| line.contains(highlight))
                .unwrap();
            let col = line.find(highlight).unwrap();
            let excerpt = format!("{line}\n{}{}", " ".repeat(col), "^".repeat(width));
            let output = fino(dir, &["check", entry]);
            let error = String::from_utf8(output.stderr).unwrap();
            assert!(!output.status.success(), "checked invalid input: {entry}");
            assert!(
                error.contains(&format!("{reported_file}:{}:{}:", index + 1, col + 1)),
                "{error}"
            );
            assert!(error.contains(&excerpt), "{error}");
        }
    }
}

#[test]
fn strict_luau_checks_a_fino_exported_row_and_its_mapped_numbers() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/type-exports");
    for file in ["rows.clj", "caller.luau"] {
        fs::copy(example.join(file), dir.join(file)).unwrap();
    }
    let caller = dir.join("caller.luau");
    let source = fs::read_to_string(&caller).unwrap();

    let emitted = success(fino(dir, &["emit", "rows.clj"]));
    assert!(
        emitted.contains("export type Row = { price: number, quantity: number }"),
        "{emitted}"
    );
    assert!(emitted.contains("function(rows: {Row})"), "{emitted}");
    assert!(
        emitted.contains("array.map(function(row: Row)"),
        "{emitted}"
    );
    assert_eq!(success(fino(dir, &["check", "caller.luau"])), "");
    assert_eq!(success(fino(dir, &["caller.luau"])), "12, 14\n");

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

    fs::write(dir.join("rows.clj"), "(export-type typeof number)\n{}\n").unwrap();
    let rejected = fino(dir, &["emit", "rows.clj"]);
    assert!(!rejected.status.success(), "{rejected:?}");
    let diagnostic = String::from_utf8(rejected.stderr).unwrap();
    assert!(
        diagnostic.contains("rows.clj:1:14: expected a Luau type identifier"),
        "{diagnostic}"
    );
}

#[test]
fn handwritten_imports_keep_their_type_checking_modes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let entry = dir.join("main.clj");
    let handwritten = "local function price(row) return row.price end\n\
        return { inferred = price(false), known = math.sin(false) }\n";
    for extension in ["lua", "luau"] {
        let name = format!("probe.{extension}");
        fs::write(&entry, format!("{{:main (fn [] (require \"./{name}\"))}}")).unwrap();
        for (header, line, inferred, known) in [
            ("--!strict\n", 3, true, true),
            ("--!nonstrict\n", 3, false, true),
            ("--!nocheck\n", 3, false, false),
            ("", 2, false, true),
        ] {
            fs::write(dir.join(&name), format!("{header}{handwritten}")).unwrap();
            let output = fino(dir, &["check", "main.clj"]);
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
    assert_eq!(success(fino(&dir, &["check", "from-lua.clj"])), "");
    assert_eq!(success(fino(&dir, &["from-lua.clj"])), "12\n");
    for (case, line, message) in [
        ("bad-price", 9, "row.price must be a number"),
        ("missing-quantity", 10, "row.quantity must be a number"),
        ("not-a-table", 5, "row must be a table"),
        ("virtual-price", 9, "row.price must be a number"),
    ] {
        let output = fino(&dir, &["from-lua.clj", case]);
        assert!(!output.status.success(), "{case}: {output:?}");
        assert!(output.stdout.is_empty(), "{case}: {output:?}");
        let diagnostic = String::from_utf8(output.stderr).unwrap();
        assert!(
            diagnostic.contains(&format!("from-lua.clj:{line}: {message}")),
            "{case}: {diagnostic}"
        );
        assert!(
            !diagnostic.contains("@fino/array.clj"),
            "{case}: {diagnostic}"
        );
    }
}

#[test]
fn mixed_runtime_errors_report_original_fino_and_luau_lines() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().canonicalize()?;
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/type-exports");
    for file in ["rows.clj", "runtime-error.luau"] {
        fs::copy(example.join(file), dir.join(file))?;
    }
    let rows = dir.join("rows.clj");
    let caller = dir.join("runtime-error.luau");
    assert_eq!(success(fino(&dir, &["check", "runtime-error.luau"])), "");

    let emitted = success(fino(&dir, &["emit", "rows.clj"]));
    let generated_line = emitted
        .lines()
        .position(|line| line.contains("error(\"quantity"))
        .unwrap()
        + 1;
    assert_ne!(generated_line, 9);
    let assert_trace = |trace: &str, rows: &Path, caller: &Path| {
        let rows = rows.display();
        let caller = caller.display();
        let frames = [
            format!("{rows}:9: quantity must be non-negative"),
            format!("{rows}:9: in function <{rows}:6>"),
            "@fino/array.clj:6: in function 'map'".to_owned(),
            format!("{rows}:5: in function 'totals'"),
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
    let error = fino::remap_runtime_error(&lua, main.call::<()>(()).unwrap_err());
    assert!(matches!(error, mlua::Error::RuntimeError(_)));
    assert_trace(&error.to_string(), &rows, &caller);

    let bundles = [false, true].map(|bytecode| fino::bundle::build(&caller, bytecode).unwrap());
    temp.close()?;
    for bundle in bundles {
        let lua = Lua::new();
        // SAFETY: This runner built the unmodified payload directly above.
        let app = unsafe { fino::bundle::load(&lua, &bundle.payload)? };
        let main: Function = app.exports.raw_get("main")?;
        let error = fino::remap_runtime_error(&lua, main.call::<()>(()).unwrap_err());
        assert_trace(
            &error.to_string(),
            Path::new("rows.clj"),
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
        dir.join("tool.clj"),
        r#"(print "initializing tool")
(let [entry (require "./main")]
  {:main (fn [ctx _argv]
           (entry.tasks.exit-code ctx ["/usr/bin/touch" "ran"]))})"#,
    )
    .unwrap();
    let marker = dir.join("ran");
    assert_eq!(success(fino(dir, &["check", "tool.clj"])), "");
    assert!(!marker.exists(), "checking ran the task's process");
    assert_eq!(success(fino(dir, &["tool.clj"])), "initializing tool\n0\n");
    assert!(
        marker.is_file(),
        "running the same entry should launch its process"
    );
}
