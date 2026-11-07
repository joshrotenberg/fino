use std::path::Path;

use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::Value;

const BUILDER: &str = include_str!("../vendor/testmore/compat/Test/Builder.lua");

fn load(runtime: &Runtime, relative: &str, global: &str) {
    let values = runtime
        .run_file(&Path::new(env!("CARGO_MANIFEST_DIR")).join(relative), &[])
        .unwrap();
    assert_eq!(values.len(), 1);
    runtime
        .lua()
        .globals()
        .set(global, values[0].clone())
        .unwrap();
}

fn engine(runtime: &Runtime) {
    let loader = runtime.lua().load(BUILDER).into_function().unwrap();
    runtime
        .lua()
        .globals()
        .set("engine_loader", loader)
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
        engine_loads = 0
        package.preload['Test.Builder'] = function(...)
          engine_loads = engine_loads + 1
          return engine_loader(...)
        end
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn import_help_and_raw_validation_precede_optional_engine_and_case_effects() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load(
            r#"
        local function forbidden() error('UNEXPECTED_EFFECT', 0) end
        package.preload['Test.Builder'] = forbidden
        io.open, os.execute, os.getenv, print = forbidden, forbidden, forbidden, forbidden
        arg = setmetatable({}, {__index=forbidden, __len=forbidden})
    "#,
        )
        .exec()
        .unwrap();
    load(&runtime, "examples/testing/test_tools.fnl", "tools");
    load(&runtime, "examples/testing/summary_tests.fnl", "suite");
    runtime
        .lua()
        .load(
            r#"
        local function forbidden() error('BODY_OR_HOOK_RAN', 0) end
        local mt = {__index=forbidden, __pairs=forbidden, __len=forbidden, __tostring=forbidden}
        local valid = {name='valid', run=forbidden}
        local bad = {
          table.pack(), table.pack(nil), table.pack(false), table.pack({}),
          table.pack(setmetatable({valid}, mt)), table.pack({[2]=valid}),
          table.pack({[0]=valid}), table.pack({[1.5]=valid}), table.pack({n=1, valid}),
          table.pack({setmetatable({}, mt)}), table.pack({{name='',run=forbidden}}),
          table.pack({{name='x\0',run=forbidden}}), table.pack({{name='\255',run=forbidden}}),
          table.pack({{name='x',run=setmetatable({}, {__call=forbidden})}}),
          table.pack({{name='x',run=forbidden,extra=true}}),
          table.pack({valid,{name='later-invalid'}}), table.pack({valid}, nil),
        }
        for _, args in ipairs(bad) do
          local ok, err = pcall(tools.check, table.unpack(args, 1, args.n))
          assert(not ok and type(err)=='string' and not err:find('RAN', 1, true))
        end
        for _, args in ipairs({table.pack(),table.pack(false),table.pack(forbidden,nil)}) do
          assert(not pcall(suite.cases, table.unpack(args, 1, args.n)))
        end
        local selected = suite.cases(forbidden)
        assert(#selected == 5 and type(selected[1].run)=='function')
        assert(package.loaded['Test.Builder'] == nil)
        assert(repl.help(tools.check).text:find('original case functions',1,true))
        assert(repl.help(suite.cases).text:find('without running them',1,true))
        assert(repl.help(selected[1].run).text:find('zero bytes',1,true))
        assert(repl.source(tools.check).text:find('(fn check',1,true))
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn source_script_and_live_workspaces_keep_engine_functions_data_and_helper_metadata() {
    let runtime = Runtime::new().unwrap();
    engine(&runtime);
    load(&runtime, "examples/test-summary.fnl", "workspace");
    runtime
        .lua()
        .load(
            r#"
        local tools = require('testing.test_tools')
        local s = workspace.stats()
        assert(s.success and s.total==5 and s.completed==5 and s.failed==0 and s.assertions==8)
        assert(select('#',workspace.stats())==1)
        assert(workspace.describe()=='Checked 5 of 5 case(s), 0 failed, 8 assertion(s).')
        assert(workspace.cases[1].data.curr_test==3)
        assert(rawequal(workspace.cases[1].run,workspace.cases[1].definition.run))
        assert(workspace.output():find('1..5',1,true))
        local before_path = package.path
        local selected = {
          {name='duplicate',run=function(t) t:ok(true,'one') end},
          {name='duplicate',run=function(t) t:ok(false,'expected false') end},
        }
        local failed = tools.check(selected)
        assert(select('#',tools.check(selected))==1)
        local initial = failed.stats()
        assert(not initial.success and initial.failed==1 and initial.assertions==2)
        assert(rawequal(failed.cases[2].definition,selected[2]))
        assert(rawequal(failed.cases[2].run,selected[2].run))
        failed.cases[2].data.is_passing = true
        failed.cases[2].data.curr_test = 9
        failed.builder.is_passing = true
        assert(failed.stats().success and failed.stats().assertions==10)
        initial.failed = 88
        assert(failed.stats().failed==0)
        failed.chunks[#failed.chunks+1] = 'EDITED_CHUNK'
        assert(failed.output():find('EDITED_CHUNK',1,true))
        local fresh = tools.check({{name='fresh',run=function(t) t:ok(true,'yes') end}})
        assert(fresh.builder~=failed.builder and fresh.chunks~=failed.chunks)
        assert(fresh.stats().success and fresh.stats().assertions==1)
        local empty = tools.check({{name='empty-body',run=function() end}}).stats()
        assert(not empty.success and empty.completed==1 and empty.failed==1 and empty.assertions==0)
        local inner
        local outer = tools.check({{name='nested',run=function(t)
          inner = tools.check({{name='inner',run=function(i) i:ok(true,'inner') end}})
          t:ok(inner.stats().success,'nested result')
        end}})
        assert(outer.stats().success and inner.builder~=outer.builder and inner.chunks~=outer.chunks)
        assert(engine_loads==1 and package.path==before_path)
        for _, name in ipairs({'stats','describe','output'}) do
          assert(repl.help(failed[name]).text:find('current',1,true))
        end
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn dispatch_snapshots_and_unexpected_errors_keep_original_identities_and_prior_effects() {
    let runtime = Runtime::new().unwrap();
    load(&runtime, "examples/testing/test_tools.fnl", "tools");
    engine(&runtime);
    runtime
        .lua()
        .load(
            r#"
        local selected = {}
        local effects = {}
        local original = function(t) effects[#effects+1]='second'; t:ok(true,'two') end
        selected[1] = {name='first',run=function(t)
          selected[2].name='mutated'
          selected[2].run=function() error('MUTATED_DISPATCH') end
          effects[#effects+1]='first'; t:ok(true,'one')
        end}
        selected[2] = {name='second',run=original}
        local w=tools.check(selected)
        assert(table.concat(effects,',')=='first,second' and w.stats().success)
        assert(w.cases[2].name=='second' and rawequal(w.cases[2].run,original))
        assert(rawequal(w.cases[2].definition,selected[2]) and selected[2].name=='mutated')
        local marker=setmetatable({}, {__tostring=function() error('COERCED') end})
        for _, item in ipairs({{value=marker},{value='UNEXPECTED_STRING'},{value=false},{}}) do
          local _, expected=pcall(error,item.value,0)
          local seen,child
          local effects={}
          local ok,err=pcall(tools.check,{
            {name='prior',run=function(t) effects[#effects+1]='prior';t:ok(true,'prior') end},
            {name='throw',run=function(t)
              seen=t;child=t.data;effects[#effects+1]='throw';t:ok(true,'partial')
              error(item.value,0)
            end},
            {name='after',run=function() effects[#effects+1]='after' end},
          })
          assert(not ok and rawequal(err,expected))
          assert(table.concat(effects,',')=='prior,throw')
          assert(seen:current_test()==1 and seen.child_name=='throw' and child.curr_test==1)
        end
        assert(tools.check({{name='recovered',run=function(t) t:ok(true,'ok') end}}).stats().success)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn case_writer_and_expected_error_case_preserve_actual_native_interruption_and_recovery() {
    for phase in ["case", "writer", "invalid"] {
        let runtime = Runtime::new().unwrap();
        load(&runtime, "examples/testing/test_tools.fnl", "tools");
        load(&runtime, "examples/testing/summary_tests.fnl", "suite");
        load(&runtime, "examples/report/summary.fnl", "summary");
        engine(&runtime);
        let globals = runtime.lua().globals();
        globals.set("phase", phase).unwrap();
        let interrupt = runtime.interrupt_handle();
        globals
            .set(
                "native_stop",
                runtime
                    .lua()
                    .create_function(move |_, ()| {
                        assert!(interrupt.request());
                        interrupt.check()?;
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
        local retained,child
        local effects={}
        local run=function(t)
          retained=t;child=t.data;effects[#effects+1]='before'
          if phase=='writer' then
            local writer=t:output();local write=writer.write
            writer.write=function(self,text) write(self,text);stop() end
            t:ok(true,'write')
          else
            t:ok(true,'prior');stop()
          end
        end
        if phase=='invalid' then
          local count=function(text,label)
            if type(text)~='string' then stop() end
            return summary.count(text,label)
          end
          local invalid=suite.cases(count)[5].run
          run=function(t)
            retained=t;child=t.data;effects[#effects+1]='before';invalid(t)
          end
        end
        local ok,err=pcall(tools.check,{
          {name='native',run=run},
          {name='after',run=function() effects[#effects+1]='after' end},
        })
        assert(not ok and rawequal(err,original))
        assert(table.concat(effects,',')=='before' and retained.child_name=='native')
        assert(retained:current_test()==0 and child.curr_test==(phase=='invalid' and 0 or 1))
        return err
    "#,
                "testing-caller-native",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        let Value::Error(error) = &values[0] else {
            panic!("typed error lost")
        };
        assert!(error.downcast_ref::<Interrupted>().is_some());
        let result = runtime
            .run_source(
                b"return tools.check({{name='fresh',run=function(t) t:ok(true,'yes') end}}).stats().success",
                "testing-caller-recovered",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        assert_eq!(result[0].as_boolean(), Some(true));
        assert!(!runtime.interrupt_handle().request());
    }
}
