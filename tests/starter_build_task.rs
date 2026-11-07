#![cfg(unix)]

use std::path::{Path, PathBuf};

use fino::{FennelProject, Interrupted, Runtime};
use mlua::Table;

fn manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/starter/fino.fnl")
}

fn host(runtime: &Runtime) {
    // Resolve the actual module before substituting file handles for fixed-copy tests.
    runtime
        .lua()
        .load("require('project_tasks')")
        .set_name("=starter-build-task-fixture")
        .exec()
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
      preparations,results,argvs,options,writes,closes={},{},{},{},{},0
      package.loaded['automation.prepare']={directories=function(...)
        local w={success=true,paths=table.pack(...)};preparations[#preparations+1]=w;return w
      end}
      package.loaded['fino.process']={run=function(argv,opts)
        argvs[#argvs+1]=argv;options[#options+1]=opts
        local r={success=true,code=0};results[#results+1]=r;return r,nil
      end}
      local native_open=original_io_open or io.open;original_io_open=native_open
      io.open=function(path,mode)
        if not (path:match('/NOTICE%.md$') or path:find('/notices/',1,true)) then return native_open(path,mode) end
        return {read=function() return 'notice' end,write=function(self) return self end,
          close=function() closes=closes+1;return true end}
      end
      io.stdout={write=function(self,text) writes[#writes+1]=text;return self end,
                 flush=function() flushes=(flushes or 0)+1;return true end}
    "#,
        )
        .set_name("=starter-build-task-fixture").exec()
        .unwrap();
}

#[test]
fn protected_build_task_returns_original_ledger_and_native_aliases_after_one_summary() {
    let runtime = Runtime::new().unwrap();
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
    host(&runtime);
    runtime
        .lua()
        .load(
            r#"
      local p=require('project_tasks');original=p['run-build']
      p['run-build']=function(...) retained=original(...);return retained end
    "#,
        )
        .set_name("=starter-build-task-fixture")
        .exec()
        .unwrap();
    let values = project.invoke("build", &[]).unwrap();
    assert_eq!(values.len(), 1);
    let saved: Table = runtime.lua().globals().get("retained").unwrap();
    assert_eq!(values[0].as_table().unwrap(), &saved);
    runtime.lua().load(r#"
      assert(retained.success and retained.completed==9 and #retained.steps==9)
      assert(#preparations==1 and rawequal(retained.steps[1].workspace,preparations[1]))
      for n=1,3 do
        assert(rawequal(retained.steps[n+1].result,results[n]) and rawequal(retained.steps[n+1].argv,argvs[n]))
        assert(options[n].stdout=='inherit' and options[n].stderr=='inherit' and options[n].input==nil)
      end
      assert(#writes==1 and flushes==1 and writes[1]=='Built 9 of 9 operation(s).\n' and closes==10)
      retained.completed=2;assert(retained.describe()=='Built 2 of 9 operation(s).')
      assert(repl.help(retained.describe).text:find('current live build records',1,true))
      assert(arg[0]=='<task:build>' and arg.n==0)
      local calls=0
      package.loaded['fino.process'].run=function() calls=calls+1;return {success=false,code=7},nil end
    "#).set_name("=starter-build-task-fixture").exec().unwrap();
    let error = project.invoke("build", &[]).unwrap_err();
    assert!(error.to_string().contains("exit 7"), "{error}");
    runtime
        .lua()
        .load("assert(#preparations==2 and #writes==1 and flushes==1 and closes==10)")
        .set_name("=starter-build-task-fixture")
        .exec()
        .unwrap();
}

#[test]
fn protected_build_task_native_interruption_keeps_prior_effects_and_recovers() {
    let runtime = Runtime::new().unwrap();
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
    host(&runtime);
    let handle = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "native_stop",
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
    runtime
        .lua()
        .load("package.loaded['fino.process'].run=function() prior=true;native_stop() end")
        .set_name("=starter-build-task-fixture")
        .exec()
        .unwrap();
    let error = project.invoke("build", &[]).unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    runtime
        .lua()
        .load("assert(prior and #preparations==1 and #writes==0 and closes==0)")
        .set_name("=starter-build-task-fixture")
        .exec()
        .unwrap();
    host(&runtime);
    let recovered = project.invoke("build", &[]).unwrap();
    assert_eq!(recovered.len(), 1);
    assert!(
        recovered[0]
            .as_table()
            .unwrap()
            .get::<bool>("success")
            .unwrap()
    );
    assert!(!runtime.interrupt_handle().request());
}
