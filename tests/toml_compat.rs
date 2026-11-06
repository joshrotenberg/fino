use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::{Function, Table, Value};

const SOURCE: &str = include_str!("../vendor/tinytoml/compat/tinytoml.lua");

#[test]
fn private_engine_does_not_install_a_public_module_or_touch_check_compile() {
    let runtime = Runtime::new().unwrap();
    runtime
        .check_source(
            b"(require :fino.toml)",
            "toml-check",
            ScriptLanguage::Fennel,
        )
        .unwrap();
    runtime
        .compile_source(b"(require :fino.toml)", "toml-compile")
        .unwrap();
    runtime
        .lua()
        .load("assert(package.preload['fino.toml']==nil and package.loaded['fino.toml']==nil)")
        .exec()
        .unwrap();
    let engine: Table = runtime
        .lua()
        .load(SOURCE)
        .set_name("@<toml-compat>")
        .eval()
        .unwrap();
    runtime.lua().globals().set("engine", engine).unwrap();
    runtime
        .lua()
        .load(
            r#"
        assert(engine._FINO_COMPAT=='numeric-errors-1')
        local marker=setmetatable({}, {__tostring=function() error('STRINGIFIED') end})
        local format=string.format
        string.format=function() error(marker,0) end
        local ok,e=pcall(engine.encode,{value=0.5})
        string.format=format
        assert(not ok and rawequal(e,marker))
        local d=engine.parse(engine.encode({value=math.maxinteger}),{load_from_string=true})
        assert(math.type(d.value)=='integer' and d.value==math.maxinteger)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn actual_native_interruption_inside_encoder_pcall_retains_its_typed_error() {
    let runtime = Runtime::new().unwrap();
    let engine: Table = runtime
        .lua()
        .load(SOURCE)
        .set_name("@<toml-compat>")
        .eval()
        .unwrap();
    runtime.lua().globals().set("engine", engine).unwrap();
    let handle = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "stop_format",
            runtime
                .lua()
                .create_function(move |_, _: mlua::MultiValue| {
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
        local original=string.format
        string.format=stop_format
        local ok,e=pcall(engine.encode,{value=0.5})
        string.format=original
        assert(not ok)
        observed_error=e
        error(e,0)
    "#,
            "toml-encoder-interrupt",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    let observed: Value = runtime.lua().globals().get("observed_error").unwrap();
    let Value::Error(observed) = observed else {
        panic!("native error became an ordinary Lua value")
    };
    assert!(
        observed.downcast_ref::<Interrupted>().is_some(),
        "{observed}"
    );
    let values = runtime
        .run_source(
            b"return engine.encode({value=1.0})",
            "toml-after-encoder-interrupt",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    assert!(
        values[0]
            .as_string()
            .unwrap()
            .to_str()
            .unwrap()
            .contains("1.0")
    );
    assert!(!runtime.interrupt_handle().request());
}

#[test]
fn actual_interruption_inside_parser_keeps_prior_effects_and_next_call_works() {
    let runtime = Runtime::new().unwrap();
    let handle = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "stop_byte",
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
        .load(
            r#"
        original_byte=string.byte
        trigger_parser=false
        string.byte=function(...)
          if trigger_parser then prior_effect=true; stop_byte() end
          return original_byte(...)
        end
    "#,
        )
        .exec()
        .unwrap();
    let result = runtime
        .lua()
        .load(SOURCE)
        .set_name("@<toml-compat>")
        .eval::<Table>();
    let restore: Function = runtime
        .lua()
        .load("return function() string.byte=original_byte end")
        .eval()
        .unwrap();
    restore.call::<()>(()).unwrap();
    runtime
        .lua()
        .globals()
        .set("engine", result.unwrap())
        .unwrap();
    let error = runtime
        .run_source(
            br#"
        trigger_parser=true
        local ok,e=pcall(engine.parse,'x=42',{load_from_string=true})
        trigger_parser=false
        assert(not ok)
        observed_error=e
        error(e,0)
    "#,
            "toml-parser-interrupt",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    assert!(runtime.lua().globals().get::<bool>("prior_effect").unwrap());
    let observed: Value = runtime.lua().globals().get("observed_error").unwrap();
    let Value::Error(observed) = observed else {
        panic!("parser lost native error type")
    };
    assert!(observed.downcast_ref::<Interrupted>().is_some());
    let values = runtime
        .run_source(
            b"return engine.parse('x=42',{load_from_string=true}).x",
            "toml-after-parser-interrupt",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    assert_eq!(values[0], Value::Integer(42));
}
