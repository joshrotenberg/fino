use std::path::Path;

use fino::{Interrupted, Project, Runtime, ScriptLanguage};

fn load(runtime: &Runtime) {
    let results = runtime
        .run_file(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("dev/fino_dev.fnl"),
            &[],
        )
        .unwrap();
    assert_eq!(results.len(), 1);
    runtime
        .lua()
        .globals()
        .set("dev", results[0].clone())
        .unwrap();
}

#[test]
fn import_validation_and_help_are_inert_before_process_loading() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load(
            r#"
        local function forbidden() error('UNEXPECTED_EFFECT',0) end
        io.open, os.execute, os.getenv, print = forbidden, forbidden, forbidden, forbidden
        package.loaded['fino.process'] = nil
        package.preload['fino.process'] = forbidden
    "#,
        )
        .exec()
        .unwrap();
    load(&runtime);
    runtime
        .lua()
        .load(
            r#"
        assert(package.loaded['fino.process'] == nil)
        for _, f in ipairs({dev.check,dev.run,dev.build,dev['run-build'],dev.test,dev['run-test'],dev['verify-rust'],dev['run-verify-rust']}) do
          assert(not pcall(f))
          assert(not pcall(f,'cargo'))
          assert(not pcall(f,'cargo','root',nil))
          for _, value in ipairs({false, 42, '', '\255', 'bad\0path',
              setmetatable({},{__tostring=function() error('COERCION') end})}) do
            local ok,e = pcall(f,value,'root')
            assert(not ok and e:find('CARGO must be',1,true))
            local ok,e = pcall(f,'cargo',value)
            assert(not ok and e:find('ROOT must be',1,true))
          end
        end
        local help = repl.help(dev.check).text
        assert(help:find('cargo root',1,true) and help:find('retain live results',1,true))
        assert(package.loaded['fino.process'] == nil)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn ordered_commands_retain_original_results_and_wrapper_summary() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime.lua().load(r#"
        local results={{success=true,code=0},{success=true,code=0}}
        local calls, printed = {}, {}
        print=function(text) printed[#printed+1]=text end
        package.loaded['fino.process']={run=function(argv,options)
          assert(options.cwd=='café root' and options.stdout=='inherit' and options.stderr=='inherit')
          assert(options.input==nil and options.env==nil)
          assert(argv[1]=='literal cargo ; *')
          calls[#calls+1]=argv
          return results[#calls],nil
        end}
        local w=dev.check('literal cargo ; *','café root')
        assert(#calls==2 and #printed==0)
        assert(table.concat(calls[1],'|')=='literal cargo ; *|fmt|--check')
        assert(table.concat(calls[2],'|')=='literal cargo ; *|clippy|--offline|--locked|--all-targets|--|-D|warnings')
        assert(w.success and w.total==2 and w.completed==2 and w.failed==nil)
        assert(#w.steps==2 and w.steps[1].name=='format' and w.steps[2].name=='clippy')
        assert(rawequal(w.steps[1].result,results[1]) and rawequal(w.steps[2].result,results[2]))
        assert(rawequal(w.steps[1].argv,calls[1]) and w.steps[1].failure==nil)
        results[1].code=17; assert(w.steps[1].result.code==17)
        assert(w:describe()=='Checked 2 of 2 step(s).' and #calls==2)
        w.completed=1; assert(w:describe()=='Checked 1 of 2 step(s).' and #calls==2)
        -- The task wrapper adds one summary and keeps inspectable results.
        calls={}
        package.loaded['fino.process'].run=function()
          calls[#calls+1]=true
          return {success=true,code=0},nil
        end
        local actual=dev.run('cargo','root')
        assert(actual.success and actual.completed==2 and #calls==2)
        assert(#printed==1 and printed[1]=='Checked 2 of 2 step(s).')
        assert(select('#',dev.check('cargo','root'))==1)
    "#).exec().unwrap();
}

#[test]
fn failure_status_identity_partial_effects_and_wrapper_policy_are_separate() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    runtime.lua().load(r#"
        local printed=0
        print=function() printed=printed+1 end
        for _, failed_at in ipairs({1,2}) do
          for _, state in ipairs({
            {result={success=false,code=7}},
            {result={success=false,signal=15}},
            {failure={kind='spawn',message='native failure'}},
            {failure={kind='io',message='partial',partial={code=9}}},
          }) do
            local calls=0
            package.loaded['fino.process']={run=function()
              calls=calls+1
              if calls==failed_at then return state.result,state.failure end
              return {success=true,code=0},nil
            end}
            local w=dev.check('cargo','root')
            assert(not w.success and w.completed==failed_at-1 and #w.steps==failed_at)
            assert(rawequal(w.failed,w.steps[failed_at]))
            assert(rawequal(w.failed.result,state.result) and rawequal(w.failed.failure,state.failure))
            local text=w:describe()
            assert(text:find(failed_at==1 and 'format' or 'clippy',1,true))
            assert(text:find(state.failure and state.failure.message or state.result.code and 'exit 7' or 'signal 15',1,true))
            assert(calls==failed_at and printed==0)
            calls=0
            local ok,e=pcall(dev.run,'cargo','root')
            assert(not ok and e:find('Check stopped at',1,true))
            assert(calls==failed_at and printed==0)
          end
        end
        local marker={kind='unexpected'}
        package.loaded['fino.process']={run=function() error(marker,0) end}
        local ok,e=pcall(dev.check,'cargo','root')
        assert(not ok and rawequal(e,marker))
    "#).exec().unwrap();
}

#[test]
fn interruption_stays_typed_and_the_next_check_can_run() {
    let runtime = Runtime::new().unwrap();
    load(&runtime);
    let interrupt = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "request_interrupt",
            runtime
                .lua()
                .create_function(move |_, ()| {
                    assert!(interrupt.request());
                    Ok(())
                })
                .unwrap(),
        )
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
        local p={}
        package.loaded['fino.process']=p
        p.run=function()
          p.run=function() return {success=true,code=0},nil end
          request_interrupt()
          local n=0; for i=1,100000 do n=n+i end
          error('INTERRUPT_NOT_PROPAGATED')
        end
    "#,
        )
        .exec()
        .unwrap();
    let error = runtime
        .run_source(
            b"(dev.run :cargo :root)",
            "dev-interruption",
            ScriptLanguage::Fennel,
            &[],
        )
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    let values = runtime
        .run_source(
            b"(dev.check :cargo :root)",
            "next-check",
            ScriptLanguage::Fennel,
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

#[test]
fn dev_manifest_does_not_change_ancestor_discovery() {
    let temp = tempfile::tempdir().unwrap();
    let before = Project::discover(temp.path())
        .ok()
        .map(|p| p.manifest().to_owned());
    std::fs::create_dir(temp.path().join("dev")).unwrap();
    std::fs::write(
        temp.path().join("dev/fino.toml"),
        include_str!("../dev/fino.toml"),
    )
    .unwrap();
    assert_eq!(
        Project::discover(temp.path())
            .ok()
            .map(|p| p.manifest().to_owned()),
        before
    );
    let project = Project::load(&temp.path().join("dev")).unwrap();
    assert_eq!(project.tasks().len(), 4);
    assert_eq!(project.tasks()["verify-rust"].function, "run-verify-rust");
    assert_eq!(project.tasks()["verify-rust"].args, ["CARGO", "ROOT"]);
    assert_eq!(project.tasks()["build"].function, "run-build");
    assert_eq!(project.tasks()["test"].function, "run-test");
    assert_eq!(project.tasks()["check"].module, "fino_dev");
    assert_eq!(project.tasks()["check"].args, ["CARGO", "ROOT"]);
}
