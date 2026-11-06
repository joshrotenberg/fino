use std::path::Path;

use fino::{Interrupted, Runtime, ScriptLanguage};

fn load(runtime: &Runtime) {
    let values = runtime
        .run_file(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("dev/fino_dev.fnl"),
            &[],
        )
        .unwrap();
    runtime
        .lua()
        .globals()
        .set("dev", values[0].clone())
        .unwrap();
}

#[test]
fn build_retains_literal_command_original_result_and_live_status_without_output() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime
        .lua()
        .load(
            r#"
      local result={success=true,code=0,stdout=nil,stderr=nil}
      local seen,options,calls,printed=nil,nil,0,{}
      print=function(text) printed[#printed+1]=text end
      package.loaded['fino.process']={run=function(argv,opts)
        calls=calls+1;seen=argv;options=opts;return result,nil
      end}
      local w=dev.build('literal cargo ; *','café root')
      assert(calls==1 and #printed==0)
      assert(table.concat(seen,'|')=='literal cargo ; *|build|--offline|--locked|--all-targets')
      assert(options.cwd=='café root' and options.stdout=='inherit' and options.stderr=='inherit')
      assert(options.input==nil and options.env==nil)
      assert(w.success and w.total==1 and w.completed==1 and #w.steps==1 and w.failed==nil)
      assert(w.steps[1].name=='build' and w.steps[1].cwd=='café root')
      assert(rawequal(w.steps[1].argv,seen) and rawequal(w.steps[1].result,result))
      result.code=17;assert(w.steps[1].result.code==17)
      assert(w.describe()=='Built 1 of 1 step(s).' and calls==1)
      w.completed=0;assert(w.describe()=='Built 0 of 1 step(s).' and calls==1)
      assert(repl.help(dev.build).text:find('retain the original live result',1,true))
      assert(repl.help(w.describe).text:find('without executing commands',1,true))
      local actual=dev['run-build']('cargo','root')
      assert(actual.success and rawequal(actual.steps[1].result,result) and calls==2)
      assert(#printed==1 and printed[1]=='Built 1 of 1 step(s).')
      assert(select('#',dev.build('cargo','root'))==1)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn build_failure_aliases_native_status_partial_data_and_unexpected_errors() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime
        .lua()
        .load(
            r#"
      local calls,printed=0,0
      print=function() printed=printed+1 end
      for _,state in ipairs({
        {result={success=false,code=7}}, {result={success=false,signal=15}},
        {failure={kind='spawn',message='missing tool'}},
        {failure={kind='io',message='partial output',partial={code=9}}},
      }) do
        package.loaded['fino.process']={run=function()
          calls=calls+1;return state.result,state.failure
        end}
        local w=dev.build('cargo','root')
        assert(not w.success and w.total==1 and w.completed==0 and #w.steps==1)
        assert(rawequal(w.failed,w.steps[1]) and rawequal(w.failed.result,state.result)
          and rawequal(w.failed.failure,state.failure))
        local count=calls
        assert(w.describe():find('Build stopped at build',1,true) and calls==count)
        local ok,e=pcall(dev['run-build'],'cargo','root')
        assert(not ok and e:find('Build stopped at build',1,true) and printed==0)
      end
      local marker=setmetatable({}, {__tostring=function() error('COERCED') end})
      package.loaded['fino.process']={run=function() error(marker,0) end}
      for _,f in ipairs({dev.build,dev['run-build']}) do
        local ok,e=pcall(f,'cargo','root');assert(not ok and rawequal(e,marker))
      end
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn build_interruption_remains_native_and_the_next_operation_recovers() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    let handle = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "stop_build",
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
    let error = runtime
        .run_source(
            br#"
      package.loaded['fino.process']={run=function()
        prior_effect=true;stop_build()
      end}
      dev['run-build']('cargo','root')
    "#,
            "build-interrupt",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    let values = runtime
        .run_source(
            br#"
      assert(prior_effect)
      package.loaded['fino.process']={run=function() return {success=true,code=0},nil end}
      return dev.build('cargo','root')
    "#,
            "build-after",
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
}
