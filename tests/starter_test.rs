#![cfg(unix)]

use std::path::{Path, PathBuf};

use fino::{FennelProject, Interrupted, Runtime, ScriptLanguage};
use mlua::{Table, Value};

fn manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/starter/fino.fnl")
}

fn module(runtime: &Runtime, name: &str, source: &str) {
    let result = runtime
        .run_file(&Path::new(env!("CARGO_MANIFEST_DIR")).join(source), &[])
        .unwrap();
    assert_eq!(result.len(), 1);
    runtime
        .lua()
        .globals()
        .get::<Table>("package")
        .unwrap()
        .get::<Table>("loaded")
        .unwrap()
        .set(name, result[0].clone())
        .unwrap();
}

fn libraries(runtime: &Runtime) {
    for (name, source) in [
        ("project_tasks", "examples/starter/tasks/project_tasks.fnl"),
        ("textstats", "examples/starter/src/textstats.fnl"),
        (
            "textstats_tests",
            "examples/starter/tests/textstats_tests.fnl",
        ),
        ("report.summary", "examples/report/summary.fnl"),
        ("testing.test_tools", "examples/testing/test_tools.fnl"),
        (
            "testing.summary_tests",
            "examples/testing/summary_tests.fnl",
        ),
    ] {
        module(runtime, name, source);
    }
    let factory = runtime
        .lua()
        .load(include_str!("../vendor/testmore/compat/Test/Builder.lua"))
        .into_function()
        .unwrap();
    runtime
        .lua()
        .globals()
        .set("engine_factory", factory)
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
      engine_evaluations=0
      package.preload['Test.Builder']=function(...)
        engine_evaluations=engine_evaluations+1;return engine_factory(...)
      end
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn import_metadata_and_zero_argument_validation_precede_optional_dependencies() {
    let runtime = Runtime::new().unwrap();
    module(
        &runtime,
        "project_tasks",
        "examples/starter/tasks/project_tasks.fnl",
    );
    runtime.lua().load(r#"
      imports=0
      local function forbidden() imports=imports+1;error('OPTIONAL_IMPORT',0) end
      for _,name in ipairs({'textstats','textstats_tests','testing.test_tools','testing.summary_tests',
                           'report.summary','Test.Builder','fino.process'}) do
        package.loaded[name]=nil;package.preload[name]=forbidden
      end
      io.open,os.execute,os.getenv,print=forbidden,forbidden,forbidden,forbidden
      local p=require('project_tasks')
      assert(repl.help(p.test).text:find('current-VM',1,true))
      assert(repl.source(p['run-test']).text:find('(fn run-test',1,true))
      for _,f in ipairs({p.test,p['run-test']}) do
        for _,args in ipairs({table.pack(nil),table.pack(false),table.pack('--help'),table.pack('fino','root')}) do
          local ok,e=pcall(f,table.unpack(args,1,args.n))
          assert(not ok and e:find('expects zero arguments',1,true) and imports==0)
        end
      end
      arg={sentinel=true};original_arg=arg
    "#).exec().unwrap();
    // Keep forbidden Lua I/O active through setup to enforce its inertness.
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
    let task = &project.tasks()["test"];
    assert!(task.args.is_empty());
    assert!(task.description.contains("current-VM"));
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
    runtime
        .lua()
        .load(
            r#"
      assert(imports==0 and rawequal(arg,original_arg) and rawequal(task,config.tasks.test.run))
      assert(not pcall(task,nil) and not pcall(task,'--help') and imports==0)
      local p=require('project_tasks');local marker={}
      p['run-test']=function(...) assert(select('#',...)==0);return marker,nil,false,task,nil end
      local v=table.pack(task());assert(v.n==5 and rawequal(v[1],marker)
        and v[2]==nil and v[3]==false and v[4]==task and v[5]==nil)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn real_cases_run_once_and_return_original_editable_workspaces_across_repeated_task_calls() {
    let runtime = Runtime::new().unwrap();
    libraries(&runtime);
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
    runtime.lua().load(r#"
      local tool=require('textstats');local factory=require('textstats_tests');local tools=require('testing.test_tools')
      original_count,original_cases=tool.count,factory.cases
      count_calls,factory_calls=0,0
      tool.count=function(...) count_calls=count_calls+1;return original_count(...) end
      factory.cases=function(count)
        assert(count==tool.count);factory_calls=factory_calls+1;definitions=original_cases(count);return definitions
      end
      local check,run=tools.check,tools.run
      tools.check=function(...) retained=check(...);return retained end
      tools.run=function(...) retained=run(...);return retained end
      writes,flushes={},0
      io.stdout={write=function(self,text) writes[#writes+1]=text;return self end,
                 flush=function() flushes=flushes+1;return true end}
      assert(engine_evaluations==0)
      local p=require('project_tasks');first=p.test()
      assert(rawequal(first,retained) and first.success==nil and first.stats().success)
      assert(factory_calls==1 and count_calls==7 and #writes==0 and flushes==0 and engine_evaluations==1)
      assert(first.stats().total==7 and first.stats().assertions==12)
      for n,c in ipairs(first.cases) do
        assert(rawequal(c.definition,definitions[n]) and rawequal(c.run,definitions[n].run))
      end
      first.chunks[#first.chunks+1]='LIVE_CHUNK';assert(first.output():find('LIVE_CHUNK',1,true))
      first.cases[1].data.curr_test=8;assert(first.stats().assertions==17)
      first.cases[1].data.is_passing=false;assert(not first.stats().success and first.stats().failed==1)
    "#).exec().unwrap();
    let values = project.invoke("test", &[]).unwrap();
    assert_eq!(values.len(), 1);
    let retained: Table = runtime.lua().globals().get("retained").unwrap();
    assert_eq!(values[0].as_table().unwrap(), &retained);
    runtime.lua().load(r#"
      assert(factory_calls==2 and count_calls==14 and engine_evaluations==1)
      assert(retained.stats().success and retained.stats().assertions==12 and retained.success==nil)
      assert(not rawequal(first,retained) and not rawequal(first.builder,retained.builder))
      assert(not first.stats().success and first.stats().assertions==17)
      assert(#writes==1 and flushes==1 and writes[1]=='Checked 7 of 7 case(s), 0 failed, 12 assertion(s).\n')
      assert(arg[0]=='<task:test>' and arg.n==0)
      assert(repl.help(retained.cases[6].run).text:find('original row',1,true))
      assert(repl.source(retained.cases[6].run).text:find('(fn editable-description',1,true))
    "#).exec().unwrap();
}

#[test]
fn real_assertion_failure_is_data_until_wrapper_and_unexpected_errors_stop_cases_unchanged() {
    let runtime = Runtime::new().unwrap();
    libraries(&runtime);
    runtime.lua().load(r#"
      local p=require('project_tasks');local tool=require('textstats');local factory=require('textstats_tests')
      local original=tool.count;local original_cases=factory.cases
      writes,flushes=0,0
      io.stdout={write=function() writes=writes+1;error('NO_OUTPUT_ON_FAILURE') end,
                 flush=function() flushes=flushes+1;error('NO_FLUSH_ON_FAILURE') end}
      local calls=0
      tool.count=function(...)
        calls=calls+1;local row=original(...);if row.file=='before' then row.bytes=99 end;return row
      end
      local failed=p.test()
      assert(not failed.stats().success and failed.stats().failed==1 and failed.stats().completed==7)
      assert(failed.output():find('describe sees current fields',1,true) and calls==7)
      local ok,e=pcall(p['run-test'])
      assert(not ok and e=='Checked 7 of 7 case(s), 1 failed, 12 assertion(s).' and calls==14)
      assert(writes==0 and flushes==0)
      tool.count=original
      assert(p.test().stats().success and failed.stats().failed==1)
      local marker=setmetatable({}, {__tostring=function() error('COERCION') end})
      for _,f in ipairs({p.test,p['run-test']}) do
        for _,item in ipairs({{value=marker},{value='ORIGINAL_STRING'},{value=false},{}}) do
          local prior,later
          factory.cases=function() return {
            {name='first',run=function(t) prior=t.data;t:ok(true,'prior');error(item.value,0) end},
            {name='later',run=function() later=true end}} end
          local _,native=pcall(error,item.value,0)
          local ok,e=pcall(f)
          assert(not ok and rawequal(e,native) and prior.curr_test==1 and not later)
          assert(writes==0 and flushes==0)
        end
      end
      factory.cases=original_cases;assert(p.test().stats().success)
    "#).exec().unwrap();
}

#[test]
fn test_presentation_retains_exact_write_flush_errors_and_completed_case_effects() {
    let runtime = Runtime::new().unwrap();
    libraries(&runtime);
    runtime.lua().load(r#"
      local p=require('project_tasks');local factory=require('textstats_tests')
      local marker=setmetatable({}, {__tostring=function() error('COERCION') end})
      for _,phase in ipairs({'write','flush'}) do
        for _,item in ipairs({{value=marker},{value='IO_FAILURE'},{value=false},{}}) do
          local bodies,writes,flushes=0,0,0
          factory.cases=function() return {{name='effect',run=function(t) bodies=bodies+1;t:ok(true,'done') end}} end
          io.stdout={write=function(self)
            writes=writes+1;if phase=='write' then return nil,item.value end;return self
          end,flush=function() flushes=flushes+1;return nil,item.value end}
          local expected=item.value;if expected==nil then expected='test summary '..phase..' failed' end
          local _,native=pcall(error,expected,0)
          local ok,e=pcall(p['run-test'])
          assert(not ok and rawequal(e,native) and bodies==1 and writes==1 and flushes==(phase=='flush' and 1 or 0))
        end
      end
    "#).exec().unwrap();
}

#[test]
fn native_case_and_presentation_interruption_preserve_original_typed_error_and_recover() {
    let runtime = Runtime::new().unwrap();
    libraries(&runtime);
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
    for phase in ["case", "write", "flush"] {
        runtime.lua().globals().set("phase", phase).unwrap();
        let values=runtime.run_source(br#"
          local p=require('project_tasks');local factory=require('textstats_tests')
          local original_cases=factory.cases;local original;local later,writes,flushes=false,0,0
          local function stop() local ok,e=pcall(native_stop);assert(not ok);original=e;error(e,0) end
          factory.cases=function() return {
            {name='first',run=function(t) prior=t.data;t:ok(true,'before');if phase=='case' then stop() end end},
            {name='later',run=function(t) later=true;t:ok(true,'after') end}} end
          io.stdout={write=function(self) writes=writes+1;if phase=='write' then stop() end;return self end,
                     flush=function() flushes=flushes+1;stop() end}
          local ok,e=pcall(p['run-test'])
          factory.cases=original_cases
          assert(not ok and rawequal(e,original) and prior.curr_test==1)
          assert(later==(phase~='case') and writes==(phase=='case' and 0 or 1) and flushes==(phase=='flush' and 1 or 0))
          return e
        "#,"starter-test-interruption",ScriptLanguage::Lua,&[]).unwrap();
        let Value::Error(error) = &values[0] else {
            panic!("native error identity lost")
        };
        assert!(error.downcast_ref::<Interrupted>().is_some());
        runtime
            .lua()
            .load(
                "io.stdout={write=function(self) return self end,flush=function() return true end}",
            )
            .exec()
            .unwrap();
        let recovered = project.invoke("test", &[]).unwrap();
        assert_eq!(recovered.len(), 1);
        runtime
            .lua()
            .globals()
            .set("recovered", recovered[0].clone())
            .unwrap();
        runtime
            .lua()
            .load("assert(recovered.stats().success and recovered.stats().assertions==12)")
            .exec()
            .unwrap();
        assert!(!runtime.interrupt_handle().request());
    }
    runtime.lua().load(r#"
      saved_factory=require('textstats_tests').cases
      require('textstats_tests').cases=function() return {{name='stop',run=function(t) prior=t.data;t:ok(true);native_stop() end}} end
    "#).exec().unwrap();
    let error = project.invoke("test", &[]).unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    runtime
        .lua()
        .load("require('textstats_tests').cases=saved_factory")
        .exec()
        .unwrap();
    let recovered = project.invoke("test", &[]).unwrap();
    assert_eq!(recovered.len(), 1);
    assert!(!runtime.interrupt_handle().request());
}
