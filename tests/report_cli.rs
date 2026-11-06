use std::path::{Path, PathBuf};

use fino::Runtime;
use mlua::{Function, Table};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/summarize.fnl")
}

fn guarded_runtime() -> Runtime {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load(
            r#"
        output = {}
        print = function(text) output[#output+1] = text end
        local function forbidden() error('INPUT_OR_OPTIONAL_MODULE_EFFECT',0) end
        io.open = forbidden
        os.execute = forbidden
        os.exit = forbidden
        for _, name in ipairs({'report.summary','fino.process','json','fino.json'}) do
          -- Remove preinstalled host modules in this isolated VM so any require
          -- reaches the guard, including fino.process which is normally loaded.
          package.loaded[name] = nil
          package.preload[name] = forbidden
        end
    "#,
        )
        .exec()
        .unwrap();
    runtime
}

#[test]
fn report_help_returns_no_values_and_never_loads_inputs_or_optional_modules() {
    for args in [
        vec!["--help".into()],
        vec!["missing input".into(), "-h".into()],
        vec!["--help".into(), "--format".into(), "json".into()],
        vec!["--format=text".into(), "--help".into()],
    ] {
        let runtime = guarded_runtime();
        let results = runtime.run_file(&script(), &args).unwrap();
        assert!(results.is_empty());
        runtime
            .lua()
            .load(
                r#"
            assert(#output == 1 and output[1]:find('Usage: summarize.fnl',1,true))
            assert(output[1]:find('-h, --help',1,true))
            for _, name in ipairs({'report.summary','fino.process','json','fino.json'}) do
              assert(package.loaded[name] == nil)
            end
        "#,
            )
            .exec()
            .unwrap();
    }
}

#[test]
fn report_rejects_bad_argv_and_missing_operands_before_input_effects() {
    for (args, message) in [
        (vec![], "Usage: summarize.fnl FILE [FILE ...]"),
        (vec!["missing".into(), "--unknown".into()], "unknown option"),
        (vec!["--help".into(), "--unknown".into()], "unknown option"),
        (vec!["-h".into(), "--help".into()], "must be used at most"),
        (vec!["--help=yes".into()], "does not take arguments"),
        (
            vec!["--format=yaml".into(), "--help".into()],
            "--format must be text or json",
        ),
        (vec!["--format=".into()], "--format must be text or json"),
        (vec!["--format".into()], "requires an argument"),
        (
            vec!["--format=text".into(), "--format=json".into()],
            "must be used at most",
        ),
    ] {
        let runtime = guarded_runtime();
        let error = runtime.run_file(&script(), &args).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
        assert!(
            !error.contains("INPUT_OR_OPTIONAL_MODULE_EFFECT"),
            "{error}"
        );
        runtime
            .lua()
            .load("assert(#output == 0 and package.loaded['report.summary'] == nil)")
            .exec()
            .unwrap();
    }
}

#[test]
fn report_keeps_actual_workspace_and_ordered_literal_operands_in_embedding() {
    let dir = tempfile::Builder::new()
        .prefix("fino report café ")
        .tempdir()
        .unwrap();
    let first = dir.path().join("two words.txt");
    std::fs::write(&first, b"one two\n").unwrap();
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load("io.stdout={write=function(self) return self end, flush=function() return true end}")
        .exec()
        .unwrap();
    let name = first.to_str().unwrap().to_owned();
    let results = runtime
        .run_file(&script(), &["--".into(), name.clone(), name.clone()])
        .unwrap();
    assert_eq!(results.len(), 1);
    let workspace = results[0].as_table().unwrap();
    assert_eq!(workspace.get::<u64>("bytes").unwrap(), 16);
    let rows: Table = workspace.get("files").unwrap();
    assert_eq!(rows.raw_len(), 2);
    assert_eq!(
        rows.get::<Table>(1).unwrap().get::<String>("file").unwrap(),
        name
    );
    rows.get::<Table>(1).unwrap().set("words", 7).unwrap();
    let refreshed: Table = workspace
        .get::<Function>("refresh")
        .unwrap()
        .call(())
        .unwrap();
    assert_eq!(*workspace, refreshed);
    assert_eq!(workspace.get::<u64>("words").unwrap(), 9);
}
