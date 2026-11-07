use std::path::Path;

use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::{Table, Value};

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

fn libraries(runtime: &Runtime) {
    load(runtime, "examples/report/summary.fnl", "report");
    load(runtime, "examples/testing/test_tools.fnl", "tools");
    load(runtime, "examples/testing/summary_tests.fnl", "base_suite");
    let engine: Table = runtime
        .lua()
        .load(include_str!("../vendor/testmore/compat/Test/Builder.lua"))
        .eval()
        .unwrap();
    runtime.lua().globals().set("engine", engine).unwrap();
    runtime
        .lua()
        .load(
            r#"
      package.loaded['report.summary']=report
      package.loaded['testing.test_tools']=tools
      package.loaded['testing.summary_tests']=base_suite
      package.loaded['Test.Builder']=engine
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn imports_metadata_and_invalid_requests_precede_optional_dependencies_and_io() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load(
            r#"
      effects=0
      local function forbidden() effects=effects+1;error('UNEXPECTED_EFFECT',0) end
      for _,name in ipairs({'report.summary','testing.summary_tests','Test.Builder'}) do
        package.preload[name]=forbidden
      end
      io.open,os.execute,os.getenv,print=forbidden,forbidden,forbidden,forbidden
    "#,
        )
        .exec()
        .unwrap();
    load(&runtime, "examples/starter/src/textstats.fnl", "tool");
    load(
        &runtime,
        "examples/starter/tests/textstats_tests.fnl",
        "suite",
    );
    runtime
        .lua()
        .load(
            r#"
      assert(effects==0)
      assert(repl.help(tool.count).text:find('original mutable row',1,true))
      assert(repl.source(tool.run).text:find('(fn run',1,true))
      assert(repl.help(suite.cases).text:find('seven ordinary cases',1,true))
      for _,args in ipairs({table.pack(),table.pack(nil),table.pack(false),table.pack('x',nil)}) do
        assert(not pcall(suite.cases,table.unpack(args,1,args.n)))
      end
      for _,bad in ipairs({false,42,'','\255','bad\0path'}) do
        assert(not pcall(tool.count,'text',bad))
        assert(not pcall(tool.read,bad))
        assert(not pcall(tool.run,bad))
      end
      assert(not pcall(tool.count,'text','label',nil))
      assert(not pcall(tool.read,'valid',nil))
      assert(not pcall(tool.run,'valid',false))
      assert(not pcall(tool.read) and not pcall(tool.run))
      assert(effects==0)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn original_rows_helpers_and_real_fennel_cases_keep_identities_and_failure_data() {
    let runtime = Runtime::new().unwrap();
    libraries(&runtime);
    load(&runtime, "examples/starter/src/textstats.fnl", "tool");
    load(
        &runtime,
        "examples/starter/tests/textstats_tests.fnl",
        "suite",
    );
    runtime
        .lua()
        .load(
            r#"
      local original=report.count
      report.count=function(...) captured=original(...);return captured end
      local values=table.pack(tool.count('one\ntwo\n','before'))
      assert(values.n==1 and rawequal(values[1],captured))
      local row=values[1];local describe=row.describe
      assert(getmetatable(row)==nil and row.bytes==8 and row.lines==2 and row.words==2)
      row.file='after';row.words=7
      assert(describe()=='after: 8 bytes, 2 lines, 7 words.' and describe==row.describe)
      assert(repl.help(describe).text:find('original row',1,true))
      assert(repl.source(describe).text:find('(fn describe',1,true))
      row.bytes=nil;assert(not pcall(describe));row.bytes=8
      local _,err=pcall(tool.count,false,'invalid')
      assert(err:find('summary.count expects text',1,true))
      local native={file='literal',bytes=1,lines=1,words=1}
      report.read=function(path) assert(path=='literal');return native end
      assert(select('#',tool.read('literal'))==1 and rawequal(tool.read('literal'),native))
      local calls=0
      local function supplied(...) calls=calls+1;return tool.count(...) end
      local cases=suite.cases(supplied)
      assert(#cases==7 and calls==0)
      local passed=tools.check(cases)
      assert(passed.stats().success and passed.stats().assertions==12 and calls==7)
      assert(rawequal(passed.cases[6].run,cases[6].run))
      assert(rawequal(passed.cases[6].definition,cases[6]))
      local failed=tools.check(suite.cases(function(text,label)
        local result=tool.count(text,label)
        if label=='before' then result.bytes=99 end
        return result
      end))
      assert(not failed.stats().success and failed.stats().failed==1)
      assert(failed.output():find('describe sees current fields',1,true))
      local fixed=tools.check(suite.cases(tool.count))
      assert(fixed.stats().success and not rawequal(fixed.builder,failed.builder))
      assert(failed.stats().failed==1)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn run_reads_once_checks_write_flush_and_preserves_original_error_values() {
    let runtime = Runtime::new().unwrap();
    libraries(&runtime);
    load(&runtime, "examples/starter/src/textstats.fnl", "tool");
    runtime
        .lua()
        .load(
            r#"
      local row={file='input',bytes=1,lines=1,words=1};local reads=0
      report.read=function(path) reads=reads+1;assert(path=='input');return row end
      local writes,flushes={},0
      io.stdout={write=function(self,text) writes[#writes+1]=text;return self end,
                 flush=function() flushes=flushes+1;return true end}
      local values=table.pack(tool.run('input'))
      assert(values.n==1 and rawequal(values[1],row) and reads==1)
      assert(#writes==1 and flushes==1 and writes[1]=='input: 1 bytes, 1 lines, 1 words.\n')
      local marker=setmetatable({}, {__tostring=function() error('COERCED') end})
      report.read=function() reads=reads+1;error(marker,0) end
      local ok,err=pcall(tool.run,'input')
      assert(not ok and rawequal(err,marker) and reads==2 and #writes==1)
      for _,phase in ipairs({'write','flush'}) do
        for _,item in ipairs({{value=marker},{value='IO_FAILURE'},{value=false},{}}) do
          local accepted={};local flushed=0;local read_count=0
          report.read=function() read_count=read_count+1;return row end
          io.stdout={write=function(self,text)
            accepted[#accepted+1]=text
            if phase=='write' then return nil,item.value end
            return self
          end,flush=function() flushed=flushed+1;return nil,item.value end}
          local ok,err=pcall(tool.run,'input')
          local expected=item.value
          if expected==nil then expected='textstats output '..phase..' failed' end
          local _,native=pcall(error,expected,0)
          assert(not ok and rawequal(err,native) and read_count==1 and #accepted==1)
          assert(flushed==(phase=='flush' and 1 or 0))
        end
        report.read=function() return row end
        io.stdout={write=function(self) if phase=='write' then error(marker,0) end;return self end,
                   flush=function() error(marker,0) end}
        local ok,err=pcall(tool.run,'input');assert(not ok and rawequal(err,marker))
      end
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn actual_native_read_write_and_flush_interruption_remain_typed_and_recover() {
    for phase in ["read", "write", "flush"] {
        let runtime = Runtime::new().unwrap();
        libraries(&runtime);
        load(&runtime, "examples/starter/src/textstats.fnl", "tool");
        let handle = runtime.interrupt_handle();
        runtime.lua().globals().set("phase", phase).unwrap();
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
        let values = runtime
            .run_source(
                br#"
          local original
          local function stop()
            local ok,e=pcall(native_stop);assert(not ok);original=e;error(e,0)
          end
          reads,writes,flushes=0,0,0
          report.read=function()
            reads=reads+1;if phase=='read' then stop() end
            return {file='input',bytes=1,lines=1,words=1}
          end
          io.stdout={write=function(self)
            writes=writes+1;if phase=='write' then stop() end;return self
          end,flush=function() flushes=flushes+1;stop() end}
          local ok,e=pcall(tool.run,'input')
          assert(not ok and rawequal(e,original) and reads==1)
          assert(writes==(phase=='read' and 0 or 1) and flushes==(phase=='flush' and 1 or 0))
          return e
        "#,
                "starter-native-interruption",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        let Value::Error(error) = &values[0] else {
            panic!("typed interruption lost")
        };
        assert!(error.downcast_ref::<Interrupted>().is_some());
        let result = runtime
            .run_source(
                br#"
          report.read=function() return {file='recovered',bytes=1,lines=1,words=1} end
          io.stdout={write=function(self) return self end,flush=function() return true end}
          return tool.run('recovered')
        "#,
                "starter-recovery",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].as_table().unwrap().get::<String>("file").unwrap(),
            "recovered"
        );
        assert!(!runtime.interrupt_handle().request());
    }
}
