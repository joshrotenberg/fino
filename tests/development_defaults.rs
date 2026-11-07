#![cfg(unix)]

use std::path::{Path, PathBuf};

use fino::{FennelProject, Interrupted, Runtime};
use mlua::{Table, Value};

fn manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("dev/fennel/fino.fnl")
}

fn expose(runtime: &Runtime, project: &FennelProject<'_>) {
    let functions = runtime.lua().create_table().unwrap();
    for (name, task) in project.tasks() {
        functions
            .set(name.as_str(), task.function().clone())
            .unwrap();
    }
    runtime.lua().globals().set("tasks", functions).unwrap();
}

#[test]
fn config_and_metadata_are_inert_and_extra_args_fail_before_optional_imports() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load(
            r#"
      local function forbidden() error('UNEXPECTED_EFFECT',0) end
      io.open,os.getenv,os.execute,print=forbidden,forbidden,forbidden,forbidden
      package.loaded['fino.process']=nil;package.preload['fino.process']=forbidden
      package.preload.fino_dev=forbidden
      arg={sentinel=true};original_arg=arg
    "#,
        )
        .exec()
        .unwrap();
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
    expose(&runtime, &project);
    for task in project.tasks().values() {
        assert_eq!(task.args, ["[CARGO]", "[ROOT]"]);
        assert!(task.description.contains("ROOT requires CARGO"));
    }
    runtime
        .lua()
        .load(
            r#"
      assert(rawequal(arg,original_arg))
      for name,f in pairs(tasks) do
        assert(repl.help(f).text:find('original live workspace',1,true))
        assert(repl.source(f).text:find('(fn '..name..' [...]',1,true))
        local ok,e=pcall(f,'cargo','root',nil)
        assert(not ok and e:find('expected [CARGO] [ROOT]',1,true))
      end
      assert(package.loaded.fino_dev==nil and package.loaded['fino.process']==nil)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn ordinary_closures_delegate_literal_overrides_exact_returns_and_unexpected_errors() {
    let runtime = Runtime::new().unwrap();
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
    expose(&runtime, &project);
    runtime
        .lua()
        .globals()
        .set(
            "expected_root",
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .canonicalize()
                .unwrap()
                .to_str()
                .unwrap(),
        )
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
      local shared={};local seen={};local module={}
      for _,name in ipairs({'run','run-test','run-build','run-verify-rust'}) do
        module[name]=function(...)
          assert(select('#',...)==2)
          seen={...};return shared,module[name],nil,false,nil
        end
      end
      package.loaded.fino_dev=module
      print=function() error('FACADE_MUST_NOT_PRINT') end
      arg={ [0]='<task:replaced>' }
      local names={check='run',test='run-test',build='run-build',['verify-rust']='run-verify-rust'}
      for name,f in pairs(tasks) do
        local values=table.pack(f())
        assert(values.n==5 and rawequal(values[1],shared) and values[2]==module[names[name]])
        assert(values[3]==nil and values[4]==false and values[5]==nil)
        assert(seen[1]=='cargo' and seen[2]==expected_root)
        f('literal cargo ; café');assert(seen[1]=='literal cargo ; café' and seen[2]==expected_root)
        f('--help','../literal root');assert(seen[1]=='--help' and seen[2]=='../literal root')
      end
      local marker=setmetatable({}, {__tostring=function() error('COERCION') end})
      for _,name in pairs(names) do module[name]=function() error(marker,0) end end
      for _,f in pairs(tasks) do local ok,e=pcall(f);assert(not ok and rawequal(e,marker)) end
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn selected_values_validate_before_process_calls_and_original_workspaces_stay_live() {
    let runtime = Runtime::new().unwrap();
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
    expose(&runtime, &project);
    runtime
        .lua()
        .load(
            r#"
      package.loaded['fino.process']=nil
      package.preload['fino.process']=function() error('PROCESS_MUST_NOT_LOAD') end
      for _,f in pairs(tasks) do
        assert(not pcall(f,nil))
        assert(not pcall(f,'cargo',nil))
        for _,bad in ipairs({false,42,'','\255','bad\0path'}) do
          local ok,e=pcall(f,bad);assert(not ok and e:find('CARGO must be',1,true))
          local ok,e=pcall(f,'cargo',bad);assert(not ok and e:find('ROOT must be',1,true))
        end
      end
      assert(package.loaded['fino.process']==nil)
      printed={};results={};argvs={}
      print=function(s) printed[#printed+1]=s end
      package.loaded['fino.process']={run=function(argv,opts)
        assert(opts.stdout=='inherit' and opts.stderr=='inherit' and opts.input==nil)
        local result={success=true,code=0};results[#results+1]=result;argvs[#argvs+1]=argv
        return result,nil
      end}
      -- Retain the underlying function's actual workspace, not just child aliases.
      local d=require('fino_dev')
      for _,name in ipairs({'run','run-test','run-build','run-verify-rust'}) do
        local original=d[name]
        d[name]=function(...) saved=original(...);return saved end
      end
    "#,
        )
        .exec()
        .unwrap();
    for name in ["check", "test", "build"] {
        let values = project.invoke(name, &[]).unwrap();
        assert_eq!(values.len(), 1);
        let saved: Table = runtime.lua().globals().get("saved").unwrap();
        assert_eq!(values[0].as_table().unwrap(), &saved);
        assert!(saved.get::<bool>("success").unwrap());
    }
    runtime
        .lua()
        .load(
            r#"
      assert(#printed==3 and printed[1]=='Checked 2 of 2 step(s).'
        and printed[2]=='Tested 1 of 1 step(s).' and printed[3]=='Built 1 of 1 step(s).')
      assert(#results==4 and rawequal(saved.steps[1].result,results[4]))
      assert(rawequal(saved.steps[1].argv,argvs[4]))
      saved.completed=0;assert(saved.describe()=='Built 0 of 1 step(s).')
    "#,
        )
        .exec()
        .unwrap();
    let values = project.invoke("verify-rust", &[]).unwrap();
    assert_eq!(values.len(), 1);
    let saved: Table = runtime.lua().globals().get("saved").unwrap();
    assert_eq!(values[0].as_table().unwrap(), &saved);
    runtime
        .lua()
        .load(
            r#"
      assert(#printed==4 and printed[4]=='Verified 3 of 3 Rust workflow(s).')
      assert(saved.success and saved.completed==3 and #saved.workspaces==3 and #results==8)
      assert(rawequal(saved.workspaces[1].steps[1].result,results[5]))
      assert(rawequal(saved.workspaces[1].steps[2].result,results[6]))
      assert(rawequal(saved.workspaces[2].steps[1].result,results[7]))
      assert(rawequal(saved.workspaces[3].steps[1].result,results[8]))
      saved.workspaces[2].completed=0
      assert(saved.workspaces[2].describe()=='Tested 0 of 1 step(s).')
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn protected_invocation_propagates_typed_interruption_and_recovers() {
    let runtime = Runtime::new().unwrap();
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
    let handle = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "stop_defaults",
            runtime
                .lua()
                .create_function(move |_, ()| {
                    assert!(handle.request());
                    handle.check()?;
                    Ok(())
                })
                .unwrap(),
        )
        .unwrap();
    for name in ["check", "test", "build", "verify-rust"] {
        runtime.lua().load("package.loaded['fino.process']={run=function() prior_effect=true;stop_defaults() end}").exec().unwrap();
        let error = project.invoke(name, &[]).unwrap_err();
        assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
        runtime.lua().load("assert(prior_effect);print=function() end;package.loaded['fino.process']={run=function() return {success=true,code=0},nil end}").exec().unwrap();
        let values = project.invoke(name, &[]).unwrap();
        assert_eq!(values.len(), 1);
        assert_ne!(values[0], Value::Nil);
    }
}
