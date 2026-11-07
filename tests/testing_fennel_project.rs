use std::path::{Path, PathBuf};

use fino::{FennelProject, Interrupted, Runtime};
use mlua::Table;

fn manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/testing/fennel/fino.fnl")
}

#[test]
fn setup_metadata_and_validation_are_inert_and_delegation_keeps_exact_returns() {
    let runtime = Runtime::new().unwrap();
    runtime.lua().load(r#"
      imports=0
      local function forbidden() imports=imports+1;error('OPTIONAL_IMPORT',0) end
      for _,name in ipairs({'testing.tasks','testing.test_tools','testing.summary_tests','report.summary','Test.Builder'}) do
        package.preload[name]=forbidden
      end
      io.open,os.execute,os.getenv,print=forbidden,forbidden,forbidden,forbidden
      arg={sentinel=true};original_arg=arg
    "#).exec().unwrap();
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
    assert_eq!(project.tasks().len(), 1);
    let task = &project.tasks()["test"];
    assert!(task.args.is_empty());
    assert!(task.description.contains("live workspace"));
    runtime
        .lua()
        .globals()
        .set("task", task.function().clone())
        .unwrap();
    runtime
        .lua()
        .globals()
        .set("config", project.config().clone())
        .unwrap();
    runtime.lua().load(r#"
      assert(imports==0 and rawequal(arg,original_arg))
      assert(rawequal(task,config.tasks.test.run))
      assert(repl.help(task).text:find('original successful live workspace',1,true))
      assert(repl.source(task).text:find('(fn test',1,true))
      for _,args in ipairs({table.pack(nil),table.pack(false),table.pack('--help'),table.pack('x','y')}) do
        local ok,e=pcall(task,table.unpack(args,1,args.n))
        assert(not ok and e:find('expects no arguments',1,true) and imports==0)
      end
      local shared={};local calls=0
      package.preload['testing.tasks']=function()
        imports=imports+1
        return {test=function(...)
          assert(select('#',...)==0);calls=calls+1;return shared,nil,false,task,nil
        end}
      end
      for i=1,2 do
        local values=table.pack(task())
        assert(values.n==5 and rawequal(values[1],shared) and values[2]==nil
          and values[3]==false and values[4]==task and values[5]==nil)
      end
      assert(calls==2 and imports==1)
      local marker=setmetatable({}, {__tostring=function() error('COERCED') end})
      package.loaded['testing.tasks'].test=function() error(marker,0) end
      local ok,e=pcall(task);assert(not ok and rawequal(e,marker))
    "#).exec().unwrap();
}

#[test]
fn public_project_invocation_retains_original_workspace_children_and_function_values() {
    let runtime = Runtime::new().unwrap();
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
    runtime
        .lua()
        .load(
            r#"
      writes,flushes={},0
      io.stdout={write=function(self,text) writes[#writes+1]=text;return self end,
                 flush=function() flushes=flushes+1;return true end}
      local tools=require('testing.test_tools')
      local original=tools.run
      tools.run=function(...) saved=original(...);return saved end
      assert(package.loaded['Test.Builder']==nil)
    "#,
        )
        .exec()
        .unwrap();
    let values = project.invoke("test", &[]).unwrap();
    assert_eq!(values.len(), 1);
    let saved: Table = runtime.lua().globals().get("saved").unwrap();
    assert_eq!(values[0].as_table().unwrap(), &saved);
    runtime
        .lua()
        .load(
            r#"
      first=saved
      assert(saved.stats().success and saved.stats().assertions==8)
      assert(#writes==1 and flushes==1 and writes[1]==saved.describe()..'\n')
      assert(rawequal(saved.cases[1].run,saved.cases[1].definition.run))
      assert(repl.help(saved.cases[1].run).text:find('zero bytes',1,true))
      saved.cases[1].data.curr_test=8
      assert(saved.stats().assertions==13)
      saved.chunks[#saved.chunks+1]='EDITED_CHUNK'
      assert(saved.output():find('EDITED_CHUNK',1,true))
      assert(arg[0]=='<task:test>' and arg.n==0)
    "#,
        )
        .exec()
        .unwrap();
    let values = project.invoke("test", &[]).unwrap();
    assert_eq!(values.len(), 1);
    runtime
        .lua()
        .load(
            r#"
      assert(not rawequal(first,saved) and not rawequal(first.builder,saved.builder))
      assert(first.stats().assertions==13 and saved.stats().assertions==8)
      assert(#writes==2 and flushes==2)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn expected_failure_and_actual_native_interruption_retain_effects_and_recover() {
    let runtime = Runtime::new().unwrap();
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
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
    runtime.lua().load(r#"
      writes=0
      io.stdout={write=function(self) writes=writes+1;return self end,flush=function() return true end}
      local suite=require('testing.summary_tests')
      original_cases=suite.cases
      suite.cases=function() return {{name='false',run=function(t)
        prior=t.data;t:ok(false,'expected')
      end}} end
    "#).exec().unwrap();
    let error = project.invoke("test", &[]).unwrap_err();
    assert!(error.to_string().contains("1 failed"));
    runtime
        .lua()
        .load(
            r#"
      assert(prior.curr_test==1 and writes==0)
      require('testing.summary_tests').cases=function() return {{name='stop',run=function(t)
        prior=t.data;t:ok(true,'before interruption');native_stop()
      end}} end
    "#,
        )
        .exec()
        .unwrap();
    let error = project.invoke("test", &[]).unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    runtime
        .lua()
        .load(
            r#"
      assert(prior.curr_test==1 and writes==0)
      require('testing.summary_tests').cases=original_cases
    "#,
        )
        .exec()
        .unwrap();
    assert_eq!(project.invoke("test", &[]).unwrap().len(), 1);
    assert!(!runtime.interrupt_handle().request());
}
