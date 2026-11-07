#![cfg(unix)]

use std::path::{Path, PathBuf};

use fino::{FennelProject, Interrupted, Runtime, ScriptLanguage};
use mlua::{Table, Value};

fn manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/starter/fino.fnl")
}

fn load_tasks(runtime: &Runtime) {
    let values = runtime
        .run_file(
            &manifest().parent().unwrap().join("tasks/project_tasks.fnl"),
            &[],
        )
        .unwrap();
    assert_eq!(values.len(), 1);
    runtime
        .lua()
        .globals()
        .set("workflows", values[0].clone())
        .unwrap();
}

#[test]
fn config_queries_validation_defaults_and_direct_delegation_preserve_original_values() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load(
            r#"
      effects=0
      local function forbidden() effects=effects+1;error('OPTIONAL_EFFECT',0) end
      for _,name in ipairs({'textstats','project_tasks','Test.Builder','fino.process'}) do
        package.loaded[name]=nil;package.preload[name]=forbidden
      end
      io.open,os.execute,os.getenv,print=forbidden,forbidden,forbidden,forbidden
      arg={sentinel=true};original_arg=arg
    "#,
        )
        .exec()
        .unwrap();
    let project = FennelProject::load(&runtime, &manifest()).unwrap();
    project.configure().unwrap();
    assert_eq!(project.tasks().len(), 5);
    let functions = runtime.lua().create_table().unwrap();
    for (name, task) in project.tasks() {
        functions
            .set(name.as_str(), task.function().clone())
            .unwrap();
    }
    runtime.lua().globals().set("tasks", functions).unwrap();
    runtime
        .lua()
        .globals()
        .set(
            "expected_root",
            manifest()
                .parent()
                .unwrap()
                .canonicalize()
                .unwrap()
                .to_str()
                .unwrap(),
        )
        .unwrap();
    assert_eq!(project.tasks()["check"].args, ["[FINO]", "[ROOT]"]);
    assert_eq!(project.tasks()["run"].args, ["FILE"]);
    assert!(project.tasks()["test"].args.is_empty());
    assert_eq!(project.tasks()["build"].args, ["[FINO]", "[ROOT]"]);
    assert_eq!(project.tasks()["verify"].args, ["[FINO]", "[ROOT]"]);
    runtime
        .lua()
        .load(
            r#"
      assert(rawequal(arg,original_arg) and effects==0)
      assert(repl.help(tasks.check).text:find('child ROOT',1,true))
      assert(repl.source(tasks.run).text:find('(fn run',1,true))
      assert(repl.help(tasks.build).text:find('child ROOT',1,true))
      assert(repl.help(tasks.verify).text:find('current-VM source functions and caches',1,true))
      assert(repl.source(tasks.verify).text:find('(fn verify',1,true))
      for _,bad in ipairs({false,42,'','\255','bad\0path'}) do
        assert(not pcall(tasks.check,bad));assert(not pcall(tasks.check,'fino',bad))
        assert(not pcall(tasks.run,bad))
        assert(not pcall(tasks.build,bad));assert(not pcall(tasks.build,'fino',bad))
        assert(not pcall(tasks.verify,bad));assert(not pcall(tasks.verify,'fino',bad))
      end
      assert(not pcall(tasks.check,nil) and not pcall(tasks.check,'fino',nil))
      assert(not pcall(tasks.check,'fino','root',nil))
      assert(not pcall(tasks.build,nil) and not pcall(tasks.build,'fino',nil))
      assert(not pcall(tasks.build,'fino','root',nil))
      assert(not pcall(tasks.verify,nil) and not pcall(tasks.verify,'fino',nil))
      assert(not pcall(tasks.verify,'fino','root',nil) and effects==0)
      assert(not pcall(tasks.run) and not pcall(tasks.run,nil))
      assert(not pcall(tasks.run,'file',nil) and effects==0)
      assert(not pcall(tasks.test,nil) and not pcall(tasks.test,'--help') and effects==0)
      local shared={};local seen
      local function delegate(...) seen=table.pack(...);return shared,delegate,nil,false,nil end
      package.loaded.project_tasks={['run-check']=delegate,['run-test']=delegate,['run-build']=delegate,['run-verify']=delegate}
      package.loaded.textstats={run=delegate}
      arg={ [0]='<task:changed>' }
      local values=table.pack(tasks.check())
      assert(values.n==5 and rawequal(values[1],shared) and values[2]==delegate
        and values[3]==nil and values[4]==false and values[5]==nil)
      assert(seen.n==2 and seen[1]=='fino' and seen[2]==expected_root)
      tasks.check('--help');assert(seen[1]=='--help' and seen[2]==expected_root)
      tasks.check('literal ; tool','../literal\\ root/')
      assert(seen[1]=='literal ; tool' and seen[2]=='../literal\\ root/')
      values=table.pack(tasks.run('--help'))
      assert(values.n==5 and rawequal(values[1],shared) and seen.n==1 and seen[1]=='--help')
      values=table.pack(tasks.test())
      assert(values.n==5 and rawequal(values[1],shared) and seen.n==0)
      values=table.pack(tasks.build())
      assert(values.n==5 and rawequal(values[1],shared) and values[2]==delegate
        and values[3]==nil and values[4]==false and values[5]==nil)
      assert(seen.n==2 and seen[1]=='fino' and seen[2]==expected_root)
      tasks.build('--help');assert(seen[1]=='--help' and seen[2]==expected_root)
      tasks.build('literal ; tool','../literal\\ root/')
      assert(seen[1]=='literal ; tool' and seen[2]=='../literal\\ root/')
      values=table.pack(tasks.verify())
      assert(values.n==5 and rawequal(values[1],shared) and values[2]==delegate
        and values[3]==nil and values[4]==false and values[5]==nil)
      assert(seen.n==2 and seen[1]=='fino' and seen[2]==expected_root)
      tasks.verify('--help');assert(seen[1]=='--help' and seen[2]==expected_root)
      tasks.verify('literal ; tool','../literal\\ root/')
      assert(seen[1]=='literal ; tool' and seen[2]=='../literal\\ root/')
      local marker=setmetatable({}, {__tostring=function() error('COERCION') end})
      package.loaded.project_tasks['run-check']=function() error(marker,0) end
      local ok,e=pcall(tasks.check);assert(not ok and rawequal(e,marker))
      package.loaded.project_tasks['run-build']=function() error(marker,0) end
      local ok,e=pcall(tasks.build);assert(not ok and rawequal(e,marker))
      package.loaded.project_tasks['run-verify']=function() error(marker,0) end
      local ok,e=pcall(tasks.verify);assert(not ok and rawequal(e,marker))
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn config_capture_handles_filesystem_root_and_literal_backslashes() {
    let runtime = Runtime::new().unwrap();
    let compiled = runtime.compile_file(&manifest()).unwrap();
    for (filename, parent) in [
        ("/fino.fnl", "/"),
        ("/literal\\root/fino.fnl", "/literal\\root"),
    ] {
        let argv = runtime.lua().create_table().unwrap();
        argv.set(0, filename).unwrap();
        runtime.lua().globals().set("arg", argv).unwrap();
        let config: Table = runtime.lua().load(&compiled).eval().unwrap();
        runtime.lua().globals().set("config", config).unwrap();
        runtime
            .lua()
            .globals()
            .set("expected_root", parent)
            .unwrap();
        runtime
            .lua()
            .load(
                r#"
          local delegate=function(f,r) assert(f=='fino' and r==expected_root) end
          package.loaded.project_tasks={['run-check']=delegate,['run-build']=delegate,['run-verify']=delegate}
          arg={};config.tasks.check.run();config.tasks.build.run();config.tasks.verify.run()
        "#,
            )
            .exec()
            .unwrap();
    }
}

#[test]
fn quiet_check_validates_before_import_and_retains_every_cutoff_native_alias_and_live_helper() {
    let runtime = Runtime::new().unwrap();
    load_tasks(&runtime);
    runtime.lua().load(r#"
      package.loaded['fino.process']=nil
      package.preload['fino.process']=function() error('PROCESS_IMPORTED',0) end
      print=function() error('HOST_SUMMARY') end
      assert(repl.help(workflows.check).text:find('ten explicit',1,true))
      assert(repl.source(workflows.check).text:find('(fn check',1,true))
      for _,bad in ipairs({false,42,'','\255','bad\0path'}) do
        assert(not pcall(workflows.check,bad,'root'))
        assert(not pcall(workflows['run-check'],'fino',bad))
      end
      assert(not pcall(workflows.check) and not pcall(workflows.check,'fino'))
      assert(not pcall(workflows.check,'fino','root',nil))
      assert(package.loaded['fino.process']==nil)
      local sources={'fino.fnl','src/main.fnl','src/textstats.fnl','src/report/summary.fnl',
        'tests/textstats_tests.fnl','tasks/project_tasks.fnl','lib/testing/test_tools.fnl',
        'lib/testing/summary_tests.fnl','lib/automation/prepare.fnl','vendor/testmore/compat/Test/Builder.lua'}
      for _,root in ipairs({'.','/','relative\\ root','relative/','/absolute ; ? café/'}) do
        for cutoff=1,11 do
          for _,mode in ipairs({'exit','signal','spawn'}) do
            local calls,results,failures={}, {}, {}
            package.loaded['fino.process']={run=function(argv,opts)
              local n=#calls+1;calls[n]=argv
              assert(opts.cwd==root and opts.stdout=='inherit' and opts.stderr=='inherit' and opts.input==nil)
              assert(#argv==4 and argv[1]=='./literal ; fino' and argv[2]=='--check'
                and argv[3]=='--' and argv[4]==sources[n])
              if n==cutoff and mode=='spawn' then
                failures[n]={kind='spawn',message='missing',code=2,partial={stdout='prior'}}
              else
                results[n]={success=n~=cutoff,code=n==cutoff and mode=='exit' and 7 or 0,
                  signal=n==cutoff and mode=='signal' and 15 or nil}
              end
              return results[n],failures[n]
            end}
            local w=workflows.check('./literal ; fino',root)
            assert(w.total==10 and w.completed==math.min(cutoff-1,10) and #w.steps==math.min(cutoff,10))
            assert(w.success==(cutoff==11) and #calls==#w.steps)
            for n,s in ipairs(w.steps) do
              assert(rawequal(s.argv,calls[n]) and s.cwd==root and s.source==sources[n])
              assert(rawequal(s.result,results[n]) and rawequal(s.failure,failures[n]))
            end
            if w.success then
              assert(w.failed==nil and w.describe()=='Checked 10 of 10 file(s).')
              w.completed=2;assert(w.describe()=='Checked 2 of 10 file(s).')
            else
              assert(rawequal(w.failed,w.steps[cutoff]))
              local status=mode=='spawn' and 'spawn: missing' or mode=='signal' and 'signal 15' or 'exit 7'
              assert(w.describe():find(status,1,true))
              w.failed.source='edited';assert(w.describe():find('edited',1,true))
            end
          end
        end
      end
      local marker=setmetatable({}, {__tostring=function() error('COERCION') end})
      local calls=0
      package.loaded['fino.process']={run=function() calls=calls+1;error(marker,0) end}
      local ok,e=pcall(workflows.check,'fino','root')
      assert(not ok and rawequal(e,marker) and calls==1)
    "#).exec().unwrap();
}

#[test]
fn wrapper_checks_output_once_and_preserves_original_failures_and_success_records() {
    let runtime = Runtime::new().unwrap();
    load_tasks(&runtime);
    runtime.lua().load(r#"
      local results={};local calls=0
      package.loaded['fino.process']={run=function()
        calls=calls+1;results[calls]={success=true,code=0};return results[calls],nil
      end}
      local writes,flushes=0,0
      io.stdout={write=function(self,text)
        writes=writes+1;assert(text=='Checked 10 of 10 file(s).\n');return self
      end,flush=function() flushes=flushes+1;return true end}
      local w=workflows['run-check']('fino','root')
      assert(calls==10 and writes==1 and flushes==1 and rawequal(w.steps[10].result,results[10]))
      local marker={}
      for _,phase in ipairs({'write','flush'}) do
        for _,value in ipairs({marker,'original-string',false}) do
          writes,flushes=0,0
          io.stdout={write=function(self)
            writes=writes+1;if phase=='write' then return nil,value end;return self
          end,flush=function() flushes=flushes+1;return nil,value end}
          local ok,e=pcall(workflows['run-check'],'fino','root')
          assert(not ok and rawequal(e,value) and writes==1 and flushes==(phase=='flush' and 1 or 0))
        end
      end
      io.stdout={write=function() error('UNEXPECTED_SUMMARY') end}
      package.loaded['fino.process']={run=function() return {success=false,code=17},nil end}
      local ok,e=pcall(workflows['run-check'],'fino','root')
      assert(not ok and e:find('exit 17',1,true))
    "#).exec().unwrap();
}

#[test]
fn protected_task_and_output_native_interruption_keep_identity_and_recover() {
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
    runtime
        .lua()
        .load("package.loaded['fino.process']={run=function() prior=true;native_stop() end}")
        .exec()
        .unwrap();
    let error = project.invoke("check", &[]).unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    load_tasks(&runtime);
    for phase in ["process", "write", "flush"] {
        runtime.lua().globals().set("phase", phase).unwrap();
        let values = runtime.run_source(br#"
          local original;local calls,writes,flushes=0,0,0
          local function stop() local ok,e=pcall(native_stop);assert(not ok);original=e;error(e,0) end
          package.loaded['fino.process']={run=function()
            calls=calls+1;if phase=='process' and calls==3 then stop() end
            return {success=true,code=0},nil
          end}
          io.stdout={write=function(self)
            writes=writes+1;if phase=='write' then stop() end;return self
          end,flush=function() flushes=flushes+1;stop() end}
          local ok,e=pcall(workflows['run-check'],'fino','root')
          assert(not ok and rawequal(e,original) and prior)
          assert(calls==(phase=='process' and 3 or 10))
          assert(writes==(phase=='process' and 0 or 1) and flushes==(phase=='flush' and 1 or 0))
          return e
        "#, "starter-check-interruption", ScriptLanguage::Lua, &[]).unwrap();
        let Value::Error(error) = &values[0] else {
            panic!("typed error lost")
        };
        assert!(error.downcast_ref::<Interrupted>().is_some());
        runtime
            .lua()
            .load(
                r#"
          package.loaded['fino.process']={run=function() return {success=true,code=0},nil end}
          io.stdout={write=function(self) return self end,flush=function() return true end}
        "#,
            )
            .exec()
            .unwrap();
        let result = project.invoke("check", &[]).unwrap();
        assert_eq!(result.len(), 1);
        assert!(
            result[0]
                .as_table()
                .unwrap()
                .get::<bool>("success")
                .unwrap()
        );
        // Idle requests return false and do not arm cancellation of a later call.
        assert!(!runtime.interrupt_handle().request());
    }
}
