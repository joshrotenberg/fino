#![cfg(unix)]

use std::path::Path;

use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::Value;

fn load(runtime: &Runtime) {
    let values = runtime
        .run_file(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/starter/tasks/project_tasks.fnl"),
            &[],
        )
        .unwrap();
    assert_eq!(values.len(), 1);
    runtime.lua().globals().set("p", values[0].clone()).unwrap();
}

const HOST: &str = r#"
  operations,opened,closed,results,argvs={},{},{},{},{}
  prepared={success=true,describe=function() return 'PREPARED' end}
  package.loaded['automation.prepare']={directories=function(...)
    parents=table.pack(...);operations[#operations+1]='prepare';return prepared
  end}
  package.loaded['fino.process']={run=function(argv,opts)
    operations[#operations+1]='compile';argvs[#argvs+1]=argv
    assert(opts.stdout=='inherit' and opts.stderr=='inherit' and opts.input==nil)
    results[#results+1]={success=true,code=0};return results[#results],nil
  end}
  io.open=function(path,mode)
    opened[#opened+1]={path=path,mode=mode}
    local f={path=path,mode=mode}
    function f:read(format) assert(format=='a' and self.mode=='rb');return 'bytes\0\255' end
    function f:write(bytes) assert(bytes=='bytes\0\255' and self.mode=='wb');return self end
    function f:close() closed[#closed+1]=self.path;return true end
    return f
  end
  print=function() error('UNEXPECTED_HOST_SUMMARY') end
"#;

#[test]
fn build_import_metadata_and_full_validation_precede_optional_imports_or_io() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load(
            r#"
      effects=0
      local function forbidden() effects=effects+1;error('OPTIONAL_EFFECT',0) end
      for _,name in ipairs({'automation.prepare','fino.fs','fino.process'}) do
        package.loaded[name]=nil;package.preload[name]=forbidden
      end
      io.open,os.execute,os.getenv,print=forbidden,forbidden,forbidden,forbidden
    "#,
        )
        .exec()
        .unwrap();
    load(&runtime);
    runtime
        .lua()
        .load(
            r#"
      assert(effects==0 and repl.help(p.build).text:find('nine-operation ledger',1,true))
      assert(repl.source(p['run-build']).text:find('(fn run-build',1,true))
      for _,f in ipairs({p.build,p['run-build']}) do
        assert(not pcall(f) and not pcall(f,'fino') and not pcall(f,'fino','root',nil))
        for _,bad in ipairs({false,42,'','\255','bad\0path'}) do
          assert(not pcall(f,bad,'root') and not pcall(f,'fino',bad))
        end
      end
      assert(effects==0)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn nine_operations_keep_original_aliases_binary_bytes_and_literal_root_bases() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime.lua().load(HOST).exec().unwrap();
    runtime.lua().load(r#"
      local sources={'src/main.fnl','src/textstats.fnl','src/report/summary.fnl'}
      local outputs={'target/textstats/main.lua','target/textstats/textstats.lua','target/textstats/report/summary.lua'}
      local notices={'NOTICE.md','FENNEL-LICENSE','ARGPARSE-LICENSE','LUNAJSON-LICENSE','TINYTOML-LICENSE'}
      for _,root in ipairs({'/','.','relative\\ root','relative/','/absolute ; ? café/'}) do
        operations,opened,closed,results,argvs={},{},{},{},{}
        local function join(name) return root..(root=='/' and '' or '/')..name end
        local w=p.build('./literal ; fino',root)
        assert(w.success and w.total==9 and w.completed==9 and #w.steps==9 and w.failed==nil)
        assert(w.describe()=='Built 9 of 9 operation(s).')
        assert(parents.n==2 and parents[1]==join('target/textstats/report') and parents[2]==join('target/textstats/notices'))
        assert(rawequal(w.steps[1].workspace,prepared) and w.steps[1].kind=='prepare')
        assert(#operations==4 and #opened==10 and #closed==10)
        for n=1,3 do
          local s=w.steps[n+1];assert(s.kind=='compile' and s.source==sources[n] and s.output==outputs[n] and s.cwd==root)
          assert(rawequal(s.result,results[n]) and rawequal(s.argv,argvs[n]) and s.failure==nil)
          local a=s.argv;assert(#a==6 and a[1]=='./literal ; fino' and a[2]=='--compile' and a[3]=='--output'
            and a[4]==outputs[n] and a[5]=='--' and a[6]==sources[n])
        end
        for n,name in ipairs(notices) do
          local s=w.steps[n+4];assert(s.kind=='copy' and s.result==true and s.failure==nil)
          assert(s.source==join(n==1 and name or 'notices/'..name))
          assert(s.output==join('target/textstats/notices/'..name))
          assert(opened[2*n-1].mode=='rb' and opened[2*n].mode=='wb')
          assert(closed[2*n-1]==s.source and closed[2*n]==s.output)
        end
        w.completed=2;assert(w.describe()=='Built 2 of 9 operation(s).')
      end
    "#).exec().unwrap();
}

#[test]
fn expected_preparation_compile_and_all_copy_failures_stop_with_live_failure_records() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime.lua().load(HOST).exec().unwrap();
    runtime.lua().load(r#"
      prepared.success=false
      package.loaded['fino.process']=nil;package.preload['fino.process']=function() error('PROCESS_IMPORTED') end
      local w=p.build('fino','root')
      assert(not w.success and w.completed==0 and #w.steps==1 and rawequal(w.failed,w.steps[1]))
      assert(rawequal(w.failed.workspace,prepared) and w.describe():find('PREPARED',1,true) and #opened==0)
      prepared.success=true
      for cutoff=1,3 do
        for _,mode in ipairs({'exit','signal','spawn'}) do
          local calls=0;local result,failure
          package.loaded['fino.process']={run=function()
            calls=calls+1
            if calls==cutoff then
              if mode=='spawn' then failure={kind='spawn',message='missing',partial={stdout='prior'}}
              else result={success=false,code=mode=='exit' and 7 or nil,signal=mode=='signal' and 15 or nil} end
              return result,failure
            end
            return {success=true,code=0},nil
          end}
          local w=p.build('fino','root')
          assert(not w.success and w.completed==cutoff and #w.steps==cutoff+1 and calls==cutoff and #opened==0)
          assert(rawequal(w.failed,w.steps[cutoff+1]) and rawequal(w.failed.result,result) and rawequal(w.failed.failure,failure))
          assert(w.describe():find(mode=='spawn' and 'spawn: missing' or mode=='signal' and 'signal 15' or 'exit 7',1,true))
        end
      end
      package.loaded['fino.process']={run=function() return {success=true,code=0},nil end}
      for copy=1,5 do
        for _,phase in ipairs({'read-open','read','source-close','write-open','write','output-close'}) do
          local source_calls,output_calls,closes=0,0,{}
          io.open=function(path,mode)
            if mode=='rb' then source_calls=source_calls+1 else output_calls=output_calls+1 end
            local selected=source_calls==copy
            if selected and (phase=='read-open' and mode=='rb' or phase=='write-open' and mode=='wb') then return nil,'OPEN',2 end
            return {read=function() if selected and phase=='read' then return nil,'READ',5 end;return 'bytes' end,
                    write=function(self) if selected and phase=='write' then return nil,'WRITE',28 end;return self end,
                    close=function() closes[#closes+1]=path
                      if selected and (phase=='source-close' and mode=='rb' or phase=='output-close' and mode=='wb') then return nil,'CLOSE',9 end
                      return true end}
          end
          local w=p.build('fino','root');local f=w.failed.failure
          assert(not w.success and w.completed==copy+3 and #w.steps==copy+4 and source_calls==copy)
          assert(rawequal(w.failed,w.steps[copy+4]) and w.failed.kind=='copy')
          assert(f.operation==(phase:find('open',1,true) and 'open' or phase:find('close',1,true) and 'close' or phase))
          local output_phase=phase=='write-open' or phase=='write' or phase=='output-close'
          assert(f.path==(output_phase and w.failed.output or w.failed.source))
          -- Output is opened only after a successful source read and close.
          assert(output_calls==copy-((phase=='read-open' or phase=='read' or phase=='source-close') and 1 or 0))
          assert(#closes==2*(copy-1)+(phase=='read-open' and 0 or (phase=='read' or phase=='source-close' or phase=='write-open') and 1 or 2))
          f.message='EDITED';assert(w.describe():find('EDITED',1,true))
        end
      end
    "#).exec().unwrap();
}

#[test]
fn copy_cleanup_preserves_secondary_failures_and_primary_thrown_values_without_coercion() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime.lua().load(HOST).exec().unwrap();
    runtime.lua().load(r#"
      local marker=setmetatable({}, {__tostring=function() error('COERCION') end})
      for _,phase in ipairs({'read','write'}) do
        for _,item in ipairs({{value=marker},{value='ORIGINAL_STRING'},{value=false},{}}) do
          local closes=0
          io.open=function(_,mode) return {
            read=function() if phase=='read' then error(item.value,0) end;return 'bytes' end,
            write=function() error(item.value,0) end,
            close=function() closes=closes+1;error('SECONDARY_CLOSE',0) end} end
          -- A write case needs a successful source close before destination open.
          if phase=='write' then
            local open=io.open;io.open=function(path,mode) local f=open(path,mode)
              if mode=='rb' then f.close=function() closes=closes+1;return true end end;return f end
          end
          local _,native=pcall(error,item.value,0)
          local ok,e=pcall(p.build,'fino','root')
          assert(not ok and rawequal(e,native) and closes==(phase=='read' and 1 or 2))
        end
        local closes=0
        io.open=function(_,mode) return {
          read=function() if phase=='read' then return nil,false,5 end;return 'bytes' end,
          write=function() return nil,false,28 end,
          close=function() closes=closes+1;if mode=='rb' and phase=='write' then return true end;return nil,'CLOSE',9 end} end
        local w=p.build('fino','root');local f=w.failed.failure
        assert(f.operation==phase and f.message==false and f.code==(phase=='read' and 5 or 28))
        assert(f['close-failure'].operation=='close' and f['close-failure'].message=='CLOSE' and f['close-failure'].code==9)
        assert(closes==(phase=='read' and 1 or 2))
      end
      for _,method in ipairs({'read','write'}) do
        local closes=0
        io.open=function(_,mode)
          if method=='write' and mode=='rb' then return {read=function() return '' end,
            close=function() closes=closes+1;return true end} end
          return setmetatable({close=function() closes=closes+1;return true end},
            {__index=function(_,key) if key==method then error(marker,0) end end})
        end
        local ok,e=pcall(p.build,'fino','root');assert(not ok and rawequal(e,marker) and closes==(method=='read' and 1 or 2))
      end
      for _,phase in ipairs({'read','write'}) do
        local closes=0
        io.open=function(_,mode) return {
          read=function() if phase=='read' then return nil,'READ',5 end;return '' end,
          write=function() return nil,'WRITE',28 end,
          close=function() closes=closes+1;if phase=='write' and mode=='rb' then return true end;error(marker,0) end} end
        local ok,e=pcall(p.build,'fino','root');assert(not ok and rawequal(e,marker) and closes==(phase=='read' and 1 or 2))
      end
      local closes=0
      io.open=function(_,mode)
        if mode=='wb' then error(marker,0) end
        return {read=function() return '' end,close=function() closes=closes+1;return true end}
      end
      local ok,e=pcall(p.build,'fino','root');assert(not ok and rawequal(e,marker) and closes==1)
      local writes=0
      io.open=function() return {read=function() return '' end,
        write=function(self,text) assert(text=='');writes=writes+1;return self end,close=function() return true end} end
      assert(p.build('fino','root').success and writes==5)
    "#).exec().unwrap();
}

#[test]
fn build_summary_uses_checked_output_and_original_successful_records() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime.lua().load(HOST).exec().unwrap();
    runtime.lua().load(r#"
      local writes,flushes=0,0
      io.stdout={write=function(self,text) writes=writes+1;assert(text=='Built 9 of 9 operation(s).\n');return self end,
                 flush=function() flushes=flushes+1;return true end}
      local w=p['run-build']('fino','root')
      assert(w.success and #w.steps==9 and writes==1 and flushes==1 and rawequal(w.steps[1].workspace,prepared))
      local marker={}
      for _,phase in ipairs({'write','flush'}) do
        for _,item in ipairs({{value=marker},{value='OUTPUT'},{value=false},{}}) do
          io.stdout={write=function(self) if phase=='write' then return nil,item.value end;return self end,
                     flush=function() return nil,item.value end}
          local expected=item.value;if expected==nil then expected='build output '..phase..' failed' end
          local _,native=pcall(error,expected,0);local ok,e=pcall(p['run-build'],'fino','root')
          assert(not ok and rawequal(e,native))
        end
      end
      prepared.success=false
      io.stdout={write=function() error('NO_OUTPUT_ON_FAILURE') end}
      local ok,e=pcall(p['run-build'],'fino','root');assert(not ok and e:find('PREPARED',1,true))
    "#).exec().unwrap();
}

#[test]
fn actual_native_copy_interruption_closes_owned_handles_and_recovers() {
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
    for phase in [
        "prepare",
        "compile",
        "read",
        "source-close",
        "write",
        "output-close",
        "summary-write",
        "summary-flush",
    ] {
        runtime.lua().load(HOST).exec().unwrap();
        runtime.lua().globals().set("phase", phase).unwrap();
        let values=runtime.run_source(br#"
          local original;local closes=0
          local function stop() local ok,e=pcall(native_stop);assert(not ok);original=e;error(e,0) end
          if phase=='prepare' then package.loaded['automation.prepare'].directories=function() stop() end end
          if phase=='compile' then package.loaded['fino.process'].run=function() operations[#operations+1]='compile';stop() end end
          io.open=function(_,mode) return {
            read=function() if phase=='read' then stop() end;return 'bytes' end,
            write=function(self) if phase=='write' then stop() end;return self end,
            close=function() closes=closes+1
              if mode=='rb' and phase=='source-close' or mode=='wb' and phase=='output-close' then stop() end
              return true end} end
          io.stdout={write=function(self) if phase=='summary-write' then stop() end;return self end,
                     flush=function() if phase=='summary-flush' then stop() end;return true end}
          local ok,e=pcall(p['run-build'],'fino','root')
          local expected_closes=(phase=='prepare' or phase=='compile') and 0
            or (phase=='read' or phase=='source-close') and 1
            or (phase=='summary-write' or phase=='summary-flush') and 10 or 2
          assert(not ok and rawequal(e,original) and closes==expected_closes)
          assert(#operations==(phase=='prepare' and 0 or phase=='compile' and 2 or 4))
          return e
        "#,"starter-build-copy-interruption",ScriptLanguage::Lua,&[]).unwrap();
        let Value::Error(error) = &values[0] else {
            panic!("native interruption identity lost")
        };
        assert!(error.downcast_ref::<Interrupted>().is_some());
        runtime.lua().load(HOST).exec().unwrap();
        let recovered = runtime
            .run_source(
                b"return p.build('fino','root')",
                "starter-build-recovery",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        assert!(
            recovered[0]
                .as_table()
                .unwrap()
                .get::<bool>("success")
                .unwrap()
        );
        assert!(!runtime.interrupt_handle().request());
    }
}
