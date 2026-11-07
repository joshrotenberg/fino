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
fn serial_calls_retain_original_workspaces_results_argv_and_live_descriptions() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime.lua().load(r#"
      local seen,results,printed={},{},{}
      print=function(s) printed[#printed+1]=s end
      package.loaded['fino.process']={run=function(argv,opts)
        assert(argv[1]=='cargo ; café' and opts.cwd=='relative root')
        assert(opts.stdout=='inherit' and opts.stderr=='inherit' and opts.input==nil and opts.env==nil)
        local result={success=true,code=0};seen[#seen+1]=argv;results[#results+1]=result
        return result,nil
      end}
      local a=dev['verify-rust']('cargo ; café','relative root')
      assert(#printed==0 and #seen==4 and a.success and a.total==3 and a.completed==3)
      assert(a.failed==nil and a['failed-name']==nil and #a.workspaces==3)
      local expected={'cargo ; café|fmt|--check',
        'cargo ; café|clippy|--offline|--locked|--all-targets|--|-D|warnings',
        'cargo ; café|test|--offline|--locked','cargo ; café|build|--offline|--locked|--all-targets'}
      for i,argv in ipairs(seen) do assert(table.concat(argv,'|')==expected[i]) end
      local steps={a.workspaces[1].steps[1],a.workspaces[1].steps[2],a.workspaces[2].steps[1],a.workspaces[3].steps[1]}
      for i,step in ipairs(steps) do
        assert(rawequal(step.result,results[i]) and rawequal(step.argv,seen[i]))
        results[i].code=10+i;assert(step.result.code==10+i)
      end
      -- Each original describe closure owns the same returned workspace table.
      local labels={'Checked 7 of 2 step(s).','Tested 7 of 1 step(s).','Built 7 of 1 step(s).'}
      for i,w in ipairs(a.workspaces) do w.completed=7;assert(w.describe()==labels[i]) end
      assert(a.describe()=='Verified 3 of 3 Rust workflow(s).' and #seen==4)
      a.completed=2;assert(a.describe()=='Verified 2 of 3 Rust workflow(s).' and #seen==4)
      assert(repl.help(dev['verify-rust']).text:find('not the full acceptance gate',1,true))
      assert(repl.help(a.describe).text:find('without I/O',1,true))
      assert(repl.source(dev['verify-rust']).text:find('(fn verify-rust',1,true))
      assert(select('#',dev['verify-rust']('cargo ; café','relative root'))==1)
      local wrapped=dev['run-verify-rust']('cargo ; café','relative root')
      assert(#printed==1 and printed[1]=='Verified 3 of 3 Rust workflow(s).')
      wrapped.completed=1;assert(wrapped.describe()=='Verified 1 of 3 Rust workflow(s).')
    "#).exec().unwrap();
}

#[test]
fn every_failed_command_stops_work_and_retains_native_failures_and_earlier_effects() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime.lua().load(r#"
      local printed=0;print=function() printed=printed+1 end
      for fail_at=1,4 do
        for _,state in ipairs({{result={success=false,code=7}},
          {result={success=false,signal=15}}, {failure={kind='spawn',message='missing'}},
          {failure={kind='io',message='partial',partial={code=9}}}}) do
          local calls,earlier=0,{}
          package.loaded['fino.process']={run=function()
            calls=calls+1
            if calls==fail_at then return state.result,state.failure end
            local result={success=true,code=0};earlier[#earlier+1]=result;return result,nil
          end}
          local a=dev['verify-rust']('cargo','root')
          local n=fail_at<=2 and 1 or fail_at-1
          local name=fail_at<=2 and 'check' or (fail_at==3 and 'test' or 'build')
          assert(calls==fail_at and #a.workspaces==n and a.completed==n-1 and not a.success)
          assert(a.total==3 and a['failed-name']==name and rawequal(a.failed,a.workspaces[n]))
          assert(rawequal(a.failed.failed.result,state.result) and rawequal(a.failed.failed.failure,state.failure))
          if fail_at>1 then assert(rawequal(a.workspaces[1].steps[1].result,earlier[1])) end
          assert(a.describe():find('Rust verification stopped at '..name,1,true) and calls==fail_at)
          if state.result then assert(a.describe():find(state.result.signal and 'signal 15' or 'exit 7',1,true))
          else assert(a.describe():find(state.failure.kind..': '..state.failure.message,1,true)) end
          calls=0;earlier={}
          local ok,e=pcall(dev['run-verify-rust'],'cargo','root')
          assert(not ok and e:find('Rust verification stopped at '..name,1,true))
          assert(calls==fail_at and printed==0)
        end
      end
    "#).exec().unwrap();
}

#[test]
fn unexpected_errors_propagate_by_identity_without_attempting_later_work() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime
        .lua()
        .load(
            r#"
      local marker=setmetatable({}, {__tostring=function() error('COERCION') end})
      for _,f in ipairs({dev['verify-rust'],dev['run-verify-rust']}) do
        local calls=0
        package.loaded['fino.process']={run=function()
          calls=calls+1;if calls==3 then error(marker,0) end
          return {success=true,code=0},nil
        end}
        local ok,e=pcall(f,'cargo','root')
        assert(not ok and rawequal(e,marker) and calls==3)
      end
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn actual_native_interruption_after_check_preserves_effects_and_recovers() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    let handle = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "stop_verify",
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
      effects=0;kept={success=true,code=0}
      package.loaded['fino.process']={run=function()
        effects=effects+1;if effects==3 then stop_verify() end
        return kept,nil
      end}
      return dev['run-verify-rust']('cargo','root')
    "#,
            "verify-interrupt",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    let values = runtime
        .run_source(
            br#"
      assert(effects==3 and kept.success)
      package.loaded['fino.process']={run=function() return kept,nil end}
      return dev['verify-rust']('cargo','root')
    "#,
            "verify-after",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    assert_eq!(values.len(), 1);
    assert_eq!(
        values[0]
            .as_table()
            .unwrap()
            .get::<i64>("completed")
            .unwrap(),
        3
    );
}
