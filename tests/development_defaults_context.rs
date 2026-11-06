//! T3-A proof of existing config context; no development facade is installed.
#![cfg(unix)]

use fino::{FennelProject, Runtime};
use mlua::{Table, Value};

#[test]
fn canonical_config_context_survives_arg_restoration_and_later_task_calls() {
    let temp = tempfile::Builder::new()
        .prefix("fino defaults café ; % ? ")
        .tempdir()
        .unwrap();
    let checkout = temp.path().join("checkout with \\ literal");
    let directory = checkout.join("dev/fennel");
    std::fs::create_dir_all(&directory).unwrap();
    let manifest = directory.join("fino.fnl");
    std::fs::write(
        &manifest,
        include_str!("fixtures/development_defaults_context.fnl"),
    )
    .unwrap();
    let alias = temp.path().join("renamed-config.fnl");
    std::os::unix::fs::symlink(&manifest, &alias).unwrap();
    let directory_alias = temp.path().join("linked-directory");
    std::os::unix::fs::symlink(&directory, &directory_alias).unwrap();

    for selected in [&manifest, &alias, &directory_alias] {
        let runtime = Runtime::new().unwrap();
        runtime
            .lua()
            .load("arg={sentinel=true}; original_arg=arg; package.loaded['fino.process']=nil; package.preload['fino.process']=function() error('PROCESS_MUST_NOT_LOAD') end")
            .exec()
            .unwrap();
        let project = FennelProject::load(&runtime, selected).unwrap();
        runtime
            .lua()
            .load("assert(rawequal(arg,original_arg)); assert(package.loaded['fino_dev']==nil and package.loaded['fino.process']==nil)")
            .exec()
            .unwrap();
        assert_eq!(project.manifest(), manifest.canonicalize().unwrap());
        project.configure().unwrap();
        let function = project.task("context").unwrap().function().clone();
        let values = project.invoke("context", &["--help".into()]).unwrap();
        assert_eq!(values.len(), 8);
        let state = values[0].as_table().unwrap();
        assert_eq!(
            state.get::<String>("config").unwrap(),
            manifest.canonicalize().unwrap().to_str().unwrap()
        );
        assert_eq!(
            state.get::<String>("root").unwrap(),
            checkout.canonicalize().unwrap().to_str().unwrap()
        );
        assert_eq!(values[1].as_function().unwrap(), &function);
        let captured_arg = values[2].as_table().unwrap();
        let task_arg = values[3].as_table().unwrap();
        let current_arg: Table = runtime.lua().globals().get("arg").unwrap();
        assert_eq!(&current_arg, task_arg);
        assert_eq!(task_arg.get::<String>(0).unwrap(), "<task:context>");
        assert!(captured_arg.get::<Value>("n").unwrap().is_nil());
        assert_eq!(captured_arg.raw_len(), 0);
        assert_eq!(values[4], Value::Nil);
        assert_eq!(values[5], Value::Boolean(false));
        assert_eq!(values[6], Value::Nil);
        assert_eq!(values[7].as_string().unwrap().to_str().unwrap(), "--help");

        runtime.lua().load("arg='replaced again'").exec().unwrap();
        let again = project.invoke("context", &[]).unwrap();
        assert_eq!(again.len(), 7);
        assert_eq!(again[0].as_table().unwrap(), state);
        assert_eq!(again[1].as_function().unwrap(), &function);
        assert_eq!(again[2].as_table().unwrap(), captured_arg);
        assert_ne!(again[3].as_table().unwrap(), task_arg);
        assert_eq!(state.get::<i64>("calls").unwrap(), 2);
        assert_eq!(
            captured_arg.get::<String>(0).unwrap(),
            manifest.canonicalize().unwrap().to_str().unwrap()
        );
    }
}
