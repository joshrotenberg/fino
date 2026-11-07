use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::{Table, Value};

const LUAUNIT: &str = include_str!("../vendor/luaunit/luaunit.lua");

#[test]
fn raw_luaunit_loses_native_interruption_and_runs_the_next_case() {
    let runtime = Runtime::new().unwrap();
    let engine: Table = runtime
        .lua()
        .load(LUAUNIT)
        .set_name("@<raw-luaunit>")
        .eval()
        .unwrap();
    runtime.lua().globals().set("unit", engine).unwrap();
    let interrupt = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "stop_case",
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
        assert(debug == nil)
        local runner = unit.LuaUnit.new()
        runner:setOutputType('NIL')
        effects = {}
        local failed = runner:runSuiteByInstancesNoCmdLineParsing({
          {'testStop', function()
            effects[#effects + 1] = 'before'
            local ok, err = pcall(stop_case)
            assert(not ok)
            original_interrupt = err
            error(err, 0)
          end},
          {'testAfter', function() effects[#effects + 1] = 'after' end},
        })
        assert(failed == 1 and runner.result.errorCount == 1)
        assert(runner.result.allTests[1].msg == 'error in error handling')
        assert(runner.result.allTests[1].status == 'ERROR')
        assert(table.concat(effects, ',') == 'before,after')
        assert(#unit.LuaUnit.instances == 0)
        return failed, runner.result.allTests[1].msg
    "#,
            "raw-luaunit-native-interruption",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    assert_eq!(values.len(), 2);
    assert_eq!(values[0].as_integer(), Some(1));
    let Value::Error(original) = runtime.lua().globals().get("original_interrupt").unwrap() else {
        panic!("fixture must deliver an actual native error to the raw engine")
    };
    assert!(original.downcast_ref::<Interrupted>().is_some());
    let recovered = runtime
        .run_source(
            b"assert(table.concat(effects, ',') == 'before,after'); return 42",
            "after-raw-luaunit-interruption",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    assert_eq!(recovered[0].as_integer(), Some(42));
    assert!(!runtime.interrupt_handle().request());
}
