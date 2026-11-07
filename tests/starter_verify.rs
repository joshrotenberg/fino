#![cfg(unix)]

use std::path::Path;

use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::{Table, Value};

fn load(runtime: &Runtime) {
    for (name, source) in [
        ("project_tasks", "examples/starter/tasks/project_tasks.fnl"),
        ("textstats", "examples/starter/src/textstats.fnl"),
        (
            "textstats_tests",
            "examples/starter/tests/textstats_tests.fnl",
        ),
        ("report.summary", "examples/report/summary.fnl"),
        (
            "testing.summary_tests",
            "examples/testing/summary_tests.fnl",
        ),
        ("testing.test_tools", "examples/testing/test_tools.fnl"),
        ("automation.prepare", "examples/project/src/prepare.fnl"),
    ] {
        let values = runtime
            .run_file(&Path::new(env!("CARGO_MANIFEST_DIR")).join(source), &[])
            .unwrap();
        assert_eq!(values.len(), 1);
        runtime
            .lua()
            .globals()
            .get::<Table>("package")
            .unwrap()
            .get::<Table>("loaded")
            .unwrap()
            .set(name, values[0].clone())
            .unwrap();
    }
    let factory = runtime
        .lua()
        .load(include_str!("../vendor/testmore/compat/Test/Builder.lua"))
        .set_name("=starter-verify-builder")
        .into_function()
        .unwrap();
    runtime
        .lua()
        .globals()
        .set("engine_factory", factory)
        .unwrap();
    runtime.lua().load(r#"
      engine_loads=0
      package.preload['Test.Builder']=function() engine_loads=engine_loads+1;return engine_factory() end
      p=require('project_tasks');tool=require('textstats');suite=require('textstats_tests');tools=require('testing.test_tools')
      original_cases=suite.cases;original_count=tool.count;original_check=tools.check
    "#).set_name("=starter-verify-setup").exec().unwrap();
}

const HOST: &str = r#"
  events,argvs,results,failures,fs_results,writes={},{},{},{},{},{}
  calls,count_calls,factory_calls,closes,flushes=0,0,0,0,0
  mode='ok';fail_at=0
  package.loaded['fino.process']={run=function(argv,opts)
    calls=calls+1;events[#events+1]=argv[2];argvs[calls]=argv
    assert(opts.stdout=='inherit' and opts.stderr=='inherit' and opts.input==nil)
    if calls==fail_at then
      if mode=='spawn' then failures[calls]={kind='spawn',message='missing',partial={stdout='prior'}}
      else results[calls]={success=false,code=mode=='exit' and 7 or nil,signal=mode=='signal' and 15 or nil} end
    else results[calls]={success=true,code=0} end
    return results[calls],failures[calls]
  end}
  package.loaded['fino.fs']={mkdir=function(path,opts)
    events[#events+1]='mkdir';assert(opts.parents==true)
    if mode=='prepare' then return nil,{kind='mkdir',message='blocked',code=20} end
    local r={path=path};fs_results[#fs_results+1]=r;return r,nil
  end}
  suite.cases=function(count) factory_calls=factory_calls+1;events[#events+1]='cases';return original_cases(count) end
  tool.count=function(...)
    count_calls=count_calls+1;events[#events+1]='count';local row=original_count(...)
    if mode=='assertion' and row.file=='before' then row.bytes=99 end;return row
  end
  tools.check=function(...) retained_test=original_check(...);return retained_test end
  local native_open=original_io_open or io.open;original_io_open=native_open
  io.open=function(path,flags)
    if not (path:match('/NOTICE%.md$') or path:find('/notices/',1,true)) then return native_open(path,flags) end
    events[#events+1]=flags
    if mode=='copy' then return nil,'MISSING_NOTICE',2 end
    return {read=function() return 'notice' end,write=function(self) return self end,
      close=function() closes=closes+1;return true end}
  end
  io.stdout={write=function(self,text) writes[#writes+1]=text;return self end,
             flush=function() flushes=flushes+1;return true end}
  print=function() error('HOST_SUMMARY') end
"#;

#[test]
fn serial_aggregate_keeps_original_workspaces_lexical_functions_and_scope_aware_live_helpers() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime
        .lua()
        .load(HOST)
        .set_name("=starter-verify-host")
        .exec()
        .unwrap();
    runtime.lua().load(r#"
      local lexical_test=p.test
      p.check=function() error('EXPORTED_CHECK_DISPATCH') end
      p.test=function() error('EXPORTED_TEST_DISPATCH') end
      p.build=function() error('EXPORTED_BUILD_DISPATCH') end
      local a=p.verify('fino ; café','other ROOT/')
      assert(select('#',p.verify('fino ; café','other ROOT/'))==1)
      assert(a.success and a.total==3 and a.completed==3 and #a.workspaces==3 and not a.failed and not a['failed-name'])
      assert(a.fino=='fino ; café' and a.root=='other ROOT/' and a['test-scope']=='current-vm')
      assert(rawequal(a['test-function'],lexical_test) and not rawequal(a['test-function'],p.test))
      assert(#writes==0 and flushes==0 and calls==26 and factory_calls==2 and count_calls==14 and engine_loads==1)
      assert(a.describe()=='Verified 3 of 3 workflow(s) for ROOT other ROOT/ with current-vm tests.')
      assert(rawequal(a.workspaces[1].steps[1].result,results[1]) and rawequal(a.workspaces[1].steps[1].argv,argvs[1]))
      assert(rawequal(a.workspaces[3].steps[2].result,results[11]) and rawequal(a.workspaces[3].steps[2].argv,argvs[11]))
      a.workspaces[1].completed=2;assert(a.workspaces[1].describe()=='Checked 2 of 10 file(s).')
      a.workspaces[3].completed=2;assert(a.workspaces[3].describe()=='Built 2 of 9 operation(s).')
      a.workspaces[2].cases[1].data.curr_test=8;assert(a.workspaces[2].stats().assertions==17)
      a.workspaces[2].chunks[#a.workspaces[2].chunks+1]='ORIGINAL_CHUNK';assert(a.workspaces[2].output():find('ORIGINAL_CHUNK',1,true))
      a.completed=2;a.root='edited';assert(a.describe()=='Verified 2 of 3 workflow(s) for ROOT edited with current-vm tests.')
      assert(repl.help(p.verify).text:find('ROOT selects filesystem targets',1,true))
      assert(repl.source(p.verify).text:find('(fn verify',1,true))
      local wrapped=p['run-verify']('fino ; café','other ROOT/')
      assert(#writes==1 and flushes==1 and writes[1]==wrapped.describe()..'\n' and calls==39)
      assert(rawequal(wrapped.workspaces[2],retained_test))
      wrapped.completed=1;assert(wrapped.describe():find('Verified 1 of 3',1,true))
      assert(events[1]=='--check' and events[10]=='--check' and events[11]=='cases' and events[12]=='count')
    "#).set_name("=starter-verify-aliases").exec().unwrap();
}

#[test]
fn each_command_assertion_preparation_and_copy_failure_stops_at_the_original_workspace() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    for fail_at in 1..=13 {
        for mode in ["exit", "signal", "spawn"] {
            runtime
                .lua()
                .load(HOST)
                .set_name("=starter-verify-host")
                .exec()
                .unwrap();
            runtime.lua().globals().set("fail_at", fail_at).unwrap();
            runtime.lua().globals().set("mode", mode).unwrap();
            runtime.lua().load(r#"
              local a=p.verify('fino','ROOT')
              local workflow=fail_at<=10 and 1 or 3
              assert(not a.success and a.completed==workflow-1 and #a.workspaces==workflow and calls==fail_at)
              assert(rawequal(a.failed,a.workspaces[workflow]) and a['failed-name']==(workflow==1 and 'check' or 'build'))
              local step=a.failed.failed
              assert(rawequal(step.result,results[fail_at]) and rawequal(step.failure,failures[fail_at]))
              assert(a.describe():find('ROOT ROOT with current-vm tests',1,true))
              assert(factory_calls==(workflow==1 and 0 or 1) and #writes==0)
              fail_at=calls+fail_at
              local ok,e=pcall(p['run-verify'],'fino','ROOT')
              assert(not ok and e:find('Verification stopped at',1,true) and #writes==0)
            "#).set_name("=starter-verify-cutoffs").exec().unwrap();
        }
    }
    for mode in ["assertion", "prepare", "copy"] {
        runtime
            .lua()
            .load(HOST)
            .set_name("=starter-verify-host")
            .exec()
            .unwrap();
        runtime.lua().globals().set("mode", mode).unwrap();
        runtime.lua().load(r#"
          local a=p.verify('fino','ROOT');assert(not a.success and #writes==0)
          if mode=='assertion' then
            assert(a.completed==1 and #a.workspaces==2 and calls==10 and #fs_results==0)
            assert(rawequal(a.failed,retained_test) and a['failed-name']=='test' and a.failed.stats().failed==1)
          else
            assert(a.completed==2 and #a.workspaces==3 and a['failed-name']=='build')
            assert(calls==(mode=='prepare' and 10 or 13))
          end
          assert(rawequal(a.failed,a.workspaces[#a.workspaces]) and a.describe():find('current-vm tests',1,true))
          local before=calls;local ok,e=pcall(p['run-verify'],'fino','ROOT')
          assert(not ok and e:find('Verification stopped at '..a['failed-name'],1,true))
          assert(e:find('ROOT ROOT with current-vm tests',1,true) and #writes==0 and flushes==0)
          assert(calls-before==(mode=='copy' and 13 or 10))
        "#).set_name("=starter-verify-failures").exec().unwrap();
    }
}

#[test]
fn validation_is_inert_and_unexpected_errors_or_output_failures_preserve_original_values() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime
        .lua()
        .load(
            r#"
      effects=0;local function forbidden() effects=effects+1;error('EFFECT',0) end
      local saved={};local names={'fino.process','automation.prepare','textstats','textstats_tests','testing.test_tools','Test.Builder'}
      for _,name in ipairs(names) do saved[name]={loaded=package.loaded[name],preload=package.preload[name]}
        package.loaded[name]=nil;package.preload[name]=forbidden end
      local open,execute,getenv,original_print=io.open,os.execute,os.getenv,print
      io.open,os.execute,os.getenv,print=forbidden,forbidden,forbidden,forbidden
      assert(repl.help(p['run-verify']).text:find('current-VM tests',1,true))
      for _,f in ipairs({p.verify,p['run-verify']}) do
        assert(not pcall(f) and not pcall(f,'fino') and not pcall(f,'fino','root',nil))
        for _,bad in ipairs({false,42,'','\255','bad\0path'}) do
          assert(not pcall(f,bad,'root') and not pcall(f,'fino',bad))
        end
      end
      assert(effects==0 and engine_loads==0)
      io.open,os.execute,os.getenv,_G.print=open,execute,getenv,original_print
      for _,name in ipairs(names) do package.loaded[name]=saved[name].loaded;package.preload[name]=saved[name].preload end
    "#,
        )
        .set_name("=starter-verify-validation")
        .exec()
        .unwrap();
    for phase in ["check", "test", "build", "summary-write", "summary-flush"] {
        runtime
            .lua()
            .load(HOST)
            .set_name("=starter-verify-host")
            .exec()
            .unwrap();
        runtime.lua().globals().set("phase", phase).unwrap();
        runtime.lua().load(r#"
          local marker=setmetatable({}, {__tostring=function() error('COERCION') end})
          for _,item in ipairs({{value=marker},{value='ORIGINAL_STRING'},{value=false},{}}) do
            local before_calls=calls;local original_run=package.loaded['fino.process'].run
            local original_factory=suite.cases
            package.loaded['fino.process'].run=function(...)
              if phase=='check' or phase=='build' and calls-before_calls==10 then error(item.value,0) end
              return original_run(...)
            end
            if phase=='test' then suite.cases=function() error(item.value,0) end end
            io.stdout={write=function(self) if phase=='summary-write' then return nil,item.value end;return self end,
                       flush=function() return nil,item.value end}
            local expected=item.value
            if expected==nil and phase:find('summary',1,true) then expected='verify output '..(phase=='summary-write' and 'write' or 'flush')..' failed' end
            local _,native=pcall(error,expected,0)
            local ok,e=pcall(p['run-verify'],'fino','ROOT')
            assert(not ok and rawequal(e,native))
            local n=calls-before_calls;assert(n==(phase=='check' and 0 or phase=='test' and 10 or phase=='build' and 10 or 13))
            package.loaded['fino.process'].run=original_run;suite.cases=original_factory
          end
        "#).set_name("=starter-verify-errors").exec().unwrap();
    }
}

#[test]
fn actual_native_interruption_in_each_workflow_and_summary_retains_prior_effects_and_recovers() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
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
    for phase in ["check", "test", "build", "summary", "summary-flush"] {
        runtime
            .lua()
            .load(HOST)
            .set_name("=starter-verify-host")
            .exec()
            .unwrap();
        runtime.lua().globals().set("phase", phase).unwrap();
        let values=runtime.run_source(br#"
          local original;local function stop() prior=true;local ok,e=pcall(native_stop);assert(not ok);original=e;error(e,0) end
          local run=package.loaded['fino.process'].run
          package.loaded['fino.process'].run=function(...)
            if phase=='check' or phase=='build' and calls==10 then stop() end;return run(...)
          end
          local factory=suite.cases
          if phase=='test' then suite.cases=function() return {{name='interrupt',run=function(t) child=t.data;t:ok(true);stop() end}} end end
          io.stdout={write=function(self) if phase=='summary' then stop() end;return self end,
                     flush=function() if phase=='summary-flush' then stop() end;return true end}
          local ok,e=pcall(p['run-verify'],'fino','ROOT');suite.cases=factory
          assert(not ok and rawequal(e,original) and prior)
          assert(calls==(phase=='check' and 0 or phase=='test' and 10 or phase=='build' and 10 or 13))
          if phase=='test' then assert(child.curr_test==1) end
          return e
        "#,"starter-verify-interruption",ScriptLanguage::Lua,&[]).unwrap();
        let Value::Error(error) = &values[0] else {
            panic!("typed interruption identity lost")
        };
        assert!(error.downcast_ref::<Interrupted>().is_some());
        runtime
            .lua()
            .load(HOST)
            .set_name("=starter-verify-host")
            .exec()
            .unwrap();
        let values = runtime
            .run_source(
                b"return p.verify('fino','ROOT')",
                "starter-verify-recovery",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        assert_eq!(values.len(), 1);
        assert!(
            values[0]
                .as_table()
                .unwrap()
                .get::<bool>("success")
                .unwrap()
        );
        assert!(!runtime.interrupt_handle().request());
    }
}

#[test]
fn verify_task_returns_original_aggregate_and_nested_workspaces_after_one_scoped_summary() {
    let runtime = Runtime::new().unwrap();
    let project = fino::FennelProject::load(
        &runtime,
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/starter/fino.fnl"),
    )
    .unwrap();
    project.configure().unwrap();
    load(&runtime);
    runtime
        .lua()
        .load(HOST)
        .set_name("=starter-verify-task-host")
        .exec()
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
      lexical_test=p.test
      local original=p['run-verify']
      p['run-verify']=function(...) retained=original(...);return retained end
    "#,
        )
        .set_name("=starter-verify-task-retain")
        .exec()
        .unwrap();
    let values = project
        .invoke("verify", &["literal ; fino".into(), "other ROOT/".into()])
        .unwrap();
    assert_eq!(values.len(), 1);
    let retained: Table = runtime.lua().globals().get("retained").unwrap();
    assert_eq!(values[0].as_table().unwrap(), &retained);
    runtime.lua().load(r#"
      assert(retained.success and retained.completed==3 and #retained.workspaces==3)
      assert(retained.fino=='literal ; fino' and retained.root=='other ROOT/' and retained['test-scope']=='current-vm')
      assert(rawequal(retained['test-function'],lexical_test))
      assert(rawequal(retained.workspaces[2],retained_test))
      assert(rawequal(retained.workspaces[1].steps[1].result,results[1]))
      assert(rawequal(retained.workspaces[3].steps[2].argv,argvs[11]))
      assert(calls==13 and factory_calls==1 and count_calls==7 and closes==10)
      assert(#writes==1 and flushes==1 and writes[1]=='Verified 3 of 3 workflow(s) for ROOT other ROOT/ with current-vm tests.\n')
      retained.workspaces[2].cases[1].data.curr_test=8
      assert(retained.workspaces[2].stats().assertions==17)
      retained.completed=2;assert(retained.describe():find('Verified 2 of 3',1,true))
      assert(arg[0]=='<task:verify>' and arg.n==2)
    "#).set_name("=starter-verify-task-aliases").exec().unwrap();
    for (mode, name) in [
        ("assertion", "test"),
        ("prepare", "build"),
        ("copy", "build"),
    ] {
        runtime
            .lua()
            .load(HOST)
            .set_name("=starter-verify-task-host")
            .exec()
            .unwrap();
        runtime.lua().globals().set("mode", mode).unwrap();
        let error = project
            .invoke("verify", &["fino".into(), "ROOT".into()])
            .unwrap_err();
        assert!(
            error.to_string().contains(&format!(
                "stopped at {name} for ROOT ROOT with current-vm tests"
            )),
            "{error}"
        );
        runtime
            .lua()
            .load("assert(#writes==0 and flushes==0)")
            .set_name("=starter-verify-task-failure")
            .exec()
            .unwrap();
    }
}

#[test]
fn verify_task_native_interruption_keeps_prior_case_data_and_recovers() {
    let runtime = Runtime::new().unwrap();
    let project = fino::FennelProject::load(
        &runtime,
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/starter/fino.fnl"),
    )
    .unwrap();
    project.configure().unwrap();
    load(&runtime);
    runtime
        .lua()
        .load(HOST)
        .set_name("=starter-verify-task-host")
        .exec()
        .unwrap();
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
        .load(
            r#"
      suite.cases=function() return {
        {name='interrupt',run=function(t) prior=t.data;t:ok(true,'prior');native_stop() end},
        {name='later',run=function() later=true end}}
      end
    "#,
        )
        .set_name("=starter-verify-task-stop")
        .exec()
        .unwrap();
    let error = project
        .invoke("verify", &["fino".into(), "ROOT".into()])
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    runtime.lua().load("assert(prior.curr_test==1 and not later and calls==10 and #writes==0 and closes==0);suite.cases=original_cases")
        .set_name("=starter-verify-task-prior").exec().unwrap();
    let values = project
        .invoke("verify", &["fino".into(), "ROOT".into()])
        .unwrap();
    assert_eq!(values.len(), 1);
    assert!(
        values[0]
            .as_table()
            .unwrap()
            .get::<bool>("success")
            .unwrap()
    );
    assert!(!runtime.interrupt_handle().request());
}
