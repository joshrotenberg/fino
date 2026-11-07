use std::path::Path;

use fino::{Interrupted, Project, Runtime, ScriptLanguage};
use mlua::{Table, Value};

const BUILDER: &str = include_str!("../vendor/testmore/compat/Test/Builder.lua");

fn load(runtime: &Runtime, relative: &str, global: &str) {
    let values = runtime
        .run_file(&Path::new(env!("CARGO_MANIFEST_DIR")).join(relative), &[])
        .unwrap();
    runtime
        .lua()
        .globals()
        .set(global, values[0].clone())
        .unwrap();
}

fn engine(runtime: &Runtime) {
    let module: Table = runtime.lua().load(BUILDER).eval().unwrap();
    runtime
        .lua()
        .globals()
        .get::<Table>("package")
        .unwrap()
        .get::<Table>("loaded")
        .unwrap()
        .set("Test.Builder", module)
        .unwrap();
}

#[test]
fn static_metadata_and_task_import_are_inert_and_arguments_precede_dependencies() {
    let project =
        Project::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/testing/fino.toml"))
            .unwrap();
    assert_eq!(project.tasks().len(), 1);
    assert_eq!(project.tasks()["test"].module, "testing.tasks");
    assert_eq!(project.tasks()["test"].function, "test");
    assert!(project.tasks()["test"].args.is_empty());
    let runtime = Runtime::new().unwrap();
    runtime.lua().load(r#"
      imports=0
      local function forbidden() imports=imports+1;error('DEPENDENCY_LOADED',0) end
      for _,name in ipairs({'testing.test_tools','testing.summary_tests','report.summary','Test.Builder'}) do
        package.preload[name]=forbidden
      end
      io.open,os.getenv,os.execute,print=forbidden,forbidden,forbidden,forbidden
      arg=setmetatable({}, {__index=forbidden,__len=forbidden})
    "#).exec().unwrap();
    load(&runtime, "examples/testing/tasks.fnl", "tasks");
    runtime.lua().load(r#"
      assert(imports==0)
      assert(repl.help(tasks.test).text:find('zero arguments',1,true))
      assert(repl.source(tasks.test).text:find('(fn test',1,true))
      for _,args in ipairs({table.pack(nil),table.pack(false),table.pack('--help'),table.pack('x','y')}) do
        local ok,err=pcall(tasks.test,table.unpack(args,1,args.n))
        assert(not ok and err:find('expects no arguments',1,true) and imports==0)
      end
      local ok,err=pcall(tasks.test)
      assert(not ok and err=='DEPENDENCY_LOADED' and imports==1)
    "#).exec().unwrap();
}

#[test]
fn run_executes_once_checks_both_output_operations_and_returns_the_original_workspace() {
    let runtime = Runtime::new().unwrap();
    engine(&runtime);
    load(&runtime, "examples/testing/test_tools.fnl", "tools");
    runtime
        .lua()
        .load(
            r#"
      local writes,flushes,bodies={},0,0
      local stdout={}
      stdout.write=function(self,text) assert(self==stdout);writes[#writes+1]=text;return self end
      stdout.flush=function(self) assert(self==stdout);flushes=flushes+1;return true end
      io.stdout=stdout
      local retained,child
      local definition={name='original',run=function(t)
        bodies=bodies+1;retained=t;child=t.data;t:ok(true,'yes')
      end}
      local result=table.pack(tools.run({definition}))
      local w=result[1]
      assert(result.n==1 and bodies==1 and flushes==1 and #writes==1)
      assert(writes[1]=='Checked 1 of 1 case(s), 0 failed, 1 assertion(s).\n')
      assert(rawequal(w.builder,retained) and rawequal(w.cases[1].data,child))
      assert(rawequal(w.cases[1].definition,definition) and rawequal(w.cases[1].run,definition.run))
      child.curr_test=7;assert(w.stats().assertions==7)
      local quiet=tools.check({definition})
      assert(quiet.stats().success and bodies==2 and #writes==1 and flushes==1)
      assert(repl.help(tools.run).text:find('original successful live workspace',1,true))
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn failed_tests_skip_presentation_and_output_failures_keep_original_errors_and_effects() {
    let runtime = Runtime::new().unwrap();
    engine(&runtime);
    load(&runtime, "examples/testing/test_tools.fnl", "tools");
    runtime.lua().load(r#"
      local writes,flushes,bodies=0,0,0
      io.stdout={write=function() writes=writes+1;error('SHOULD_NOT_WRITE') end,
                 flush=function() flushes=flushes+1;error('SHOULD_NOT_FLUSH') end}
      local selected={
        {name='false',run=function(t) bodies=bodies+1;t:ok(false,'expected') end},
        {name='later',run=function(t) bodies=bodies+1;t:ok(true,'later') end},
      }
      local ok,err=pcall(tools.run,selected)
      assert(not ok and err=='Checked 2 of 2 case(s), 1 failed, 2 assertion(s).')
      assert(bodies==2 and writes==0 and flushes==0)
      assert(tools.check(selected).stats().failed==1 and writes==0 and flushes==0)
      local marker=setmetatable({}, {__tostring=function() error('COERCED') end})
      for _,phase in ipairs({'write','flush'}) do
        for _,item in ipairs({{value=marker},{value='NATIVE_FAILURE'},{value=false},{}}) do
          local accepted={}
          local flushed=0
          local body=0
          io.stdout={write=function(self,text)
            accepted[#accepted+1]=text
            if phase=='write' then return nil,item.value end
            return self
          end,flush=function()
            flushed=flushed+1;return nil,item.value
          end}
          local ok,err=pcall(tools.run,{{name='success',run=function(t) body=body+1;t:ok(true,'ok') end}})
          local expected=item.value
          if expected==nil then expected='test summary '..phase..' failed' end
          local _,native=pcall(error,expected,0)
          assert(not ok and rawequal(err,native) and body==1 and #accepted==1)
          assert(flushed==(phase=='flush' and 1 or 0))
        end
        io.stdout={write=function(self) if phase=='write' then error(marker,0) end;return self end,
                   flush=function() error(marker,0) end}
        local ok,err=pcall(tools.run,{{name='success',run=function(t) t:ok(true,'yes') end}})
        assert(not ok and rawequal(err,marker))
      end
    "#).exec().unwrap();
}

#[test]
fn static_task_invocation_preserves_the_actual_successful_return() {
    let runtime = Runtime::new().unwrap();
    let project =
        Project::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/testing/fino.toml"))
            .unwrap();
    project.configure(&runtime).unwrap();
    runtime
        .lua()
        .load(
            r#"
      local tools=require('testing.test_tools')
      local run=tools.run
      tools.run=function(...)
        captured=run(...);return captured
      end
      writes,flushes={},0
      io.stdout={write=function(self,text) writes[#writes+1]=text;return self end,
                 flush=function() flushes=flushes+1;return true end}
    "#,
        )
        .exec()
        .unwrap();
    let values = project.invoke(&runtime, "test", &[]).unwrap();
    assert_eq!(values.len(), 1);
    runtime
        .lua()
        .globals()
        .set("returned", values[0].clone())
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
      assert(rawequal(returned,captured) and returned.stats().success)
      assert(returned.stats().assertions==8 and #writes==1 and flushes==1)
      local child=returned.cases[1].data
      child.curr_test=8
      assert(returned.stats().assertions==13)
      assert(arg[0]=='<task:test>')
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn body_write_and_flush_keep_actual_native_interruption_and_recover() {
    for phase in ["body", "write", "flush"] {
        let runtime = Runtime::new().unwrap();
        engine(&runtime);
        load(&runtime, "examples/testing/test_tools.fnl", "tools");
        let globals = runtime.lua().globals();
        globals.set("phase", phase).unwrap();
        let handle = runtime.interrupt_handle();
        globals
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
        let values = runtime
            .run_source(
                br#"
          local original
          local function stop()
            local ok,err=pcall(native_stop);assert(not ok);original=err;error(err,0)
          end
          local bodies=0
          local writes={}
          io.stdout={write=function(self,text)
            writes[#writes+1]=text;if phase=='write' then stop() end;return self
          end,flush=function() if phase=='flush' then stop() end;return true end}
          local ok,err=pcall(tools.run,{{name='native',run=function(t)
            bodies=bodies+1;t:ok(true,'prior');if phase=='body' then stop() end
          end}})
          assert(not ok and rawequal(err,original) and bodies==1)
          assert(#writes==(phase=='body' and 0 or 1))
          io.stdout={write=function(self) return self end,flush=function() return true end}
          return err
        "#,
                "task-wrapper-interruption",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        let Value::Error(error) = &values[0] else {
            panic!("typed interruption lost")
        };
        assert!(error.downcast_ref::<Interrupted>().is_some());
        assert!(runtime.run_source(
            b"return tools.run({{name='fresh',run=function(t) t:ok(true,'ok') end}}).stats().success",
            "task-wrapper-recovery", ScriptLanguage::Lua, &[]).unwrap()[0].as_boolean().unwrap());
        assert!(!runtime.interrupt_handle().request());
    }
}
