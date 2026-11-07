use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::{Table, Value};

const LUAUNIT: &str = include_str!("../vendor/luaunit/luaunit.lua");
const LESTER: &str = include_str!("../vendor/lester/lester.lua");

#[test]
fn raw_lester_presentation_loses_the_error_while_runtime_retains_uncaught_cancellation() {
    for traceback in [true, false] {
        let runtime = Runtime::new().unwrap();
        let engine: Table = runtime
            .lua()
            .load(LESTER)
            .set_name("@<raw-lester>")
            .eval()
            .unwrap();
        engine.set("quiet", true).unwrap();
        engine.set("color", false).unwrap();
        engine.set("utf8term", false).unwrap();
        engine.set("show_error", false).unwrap();
        engine.set("stop_on_fail", false).unwrap();
        engine.set("show_traceback", traceback).unwrap();
        engine.set("filter", "").unwrap();
        runtime.lua().globals().set("lester", engine).unwrap();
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
            effects = {}
            local ok, err = pcall(function()
              lester.describe('native', function()
                lester.it('stop', function()
                  effects[#effects + 1] = 'before'
                  local stopped, native = pcall(stop_case)
                  assert(not stopped)
                  original_interrupt = native
                  error(native, 0)
                end)
                lester.it('after', function() effects[#effects + 1] = 'after' end)
              end)
            end)
            assert(not ok and type(err) == 'string' and err:find('debug', 1, true))
            return ok, err
        "#,
                "raw-lester-native-interruption",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!(values[0].as_boolean(), Some(false));
        assert!(
            values[1]
                .as_string()
                .unwrap()
                .to_str()
                .unwrap()
                .contains("debug")
        );
        let Value::Error(original) = runtime.lua().globals().get("original_interrupt").unwrap()
        else {
            panic!("fixture must deliver an actual native error to the raw engine")
        };
        assert!(original.downcast_ref::<Interrupted>().is_some());
        // Uncaught script errors still pass through Runtime's normal
        // interruption policy, even after upstream loses the original value.
        let uncaught = runtime
            .run_source(
                b"lester.it('uncaught', stop_case)",
                "raw-lester-uncaught-interruption",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap_err();
        assert!(uncaught.downcast_ref::<Interrupted>().is_some());
        let recovered = runtime
            .run_source(
                b"assert(table.concat(effects, ',') == 'before'); return 42",
                "after-raw-lester-interruption",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        assert_eq!(recovered[0].as_integer(), Some(42));
        assert!(!runtime.interrupt_handle().request());
    }
}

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
