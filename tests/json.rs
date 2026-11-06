use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::{Function, Table};

#[test]
fn lazy_modules_separate_vms_and_check_compile_do_not_evaluate_json() {
    let runtime = Runtime::new().unwrap();
    let source = b"(require :fino.json)";
    runtime
        .check_source(source, "json-check", ScriptLanguage::Fennel)
        .unwrap();
    runtime.compile_source(source, "json-compile").unwrap();
    runtime
        .lua()
        .load(
            r#"
        assert(package.loaded['fino.json']==nil)
        assert(package.loaded['fino._lunajson_decoder']==nil)
        assert(package.loaded['fino._lunajson_encoder']==nil)
        local j=require('fino.json')
        assert(rawequal(j,require('fino.json')))
        assert(rawequal(j.null,j.decode('null')))
    "#,
        )
        .exec()
        .unwrap();
    assert!(
        Runtime::new()
            .unwrap()
            .lua()
            .load("return package.loaded['fino.json']==nil")
            .eval::<bool>()
            .unwrap()
    );
}

#[test]
fn shared_public_corpus_runs_with_the_actual_embedded_engine() {
    Runtime::new()
        .unwrap()
        .lua()
        .load(include_str!("fixtures/json_api.lua"))
        .exec()
        .unwrap();
}

#[test]
fn metadata_describes_actual_functions_without_running_json() {
    let runtime = Runtime::new().unwrap();
    let module: Table = runtime
        .lua()
        .load("return require('fino.json')")
        .eval()
        .unwrap();
    let repl: Table = runtime.lua().globals().get("repl").unwrap();
    for (name, description) in [
        ("encode", "without I/O or callbacks"),
        ("decode", "one complete UTF-8 JSON document"),
        ("array", "ordinary Lua array"),
        ("object", "string-keyed JSON object"),
    ] {
        let function: Function = module.get(name).unwrap();
        let help: Table = repl
            .get::<Function>("help")
            .unwrap()
            .call(function.clone())
            .unwrap();
        assert!(help.get::<String>("text").unwrap().contains(description));
        assert_eq!(function, module.get::<Function>(name).unwrap());
    }
}

#[test]
fn unexpected_engine_objects_are_rethrown_without_stringification() {
    let runtime = Runtime::new().unwrap();
    runtime.lua().load(r#"
        local marker=setmetatable({tag='unexpected'},{__tostring=function() error('STRINGIFIED') end})
        package.loaded['fino._lunajson_decoder']=function() return function() error(marker,0) end end
        package.loaded['fino._lunajson_encoder']=function() return function() error(marker,0) end end
        local j=require('fino.json')
        for _,f in ipairs({function() return j.decode('{}') end,function() return j.encode({}) end}) do
          local ok,e=pcall(f); assert(not ok and rawequal(e,marker))
        end
    "#).exec().unwrap();
}

#[test]
fn actual_interruption_inside_decoder_stays_typed_and_next_call_works() {
    let runtime = Runtime::new().unwrap();
    let handle = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "interrupt_json",
            runtime
                .lua()
                .create_function(move |_, ()| {
                    assert!(handle.request());
                    Ok(())
                })
                .unwrap(),
        )
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
        local original=require('fino._lunajson_decoder')
        local first=true
        package.loaded['fino._lunajson_decoder']=function()
          if not first then return original() end
          first=false
          return function()
            interrupt_json()
            local n=0;for i=1,100000 do n=n+i end
            error('INTERRUPT_NOT_PROPAGATED')
          end
        end
    "#,
        )
        .exec()
        .unwrap();
    let error = runtime
        .run_source(
            b"return require('fino.json').decode('{}')",
            "json-interrupt",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    let values = runtime
        .run_source(
            b"return require('fino.json').decode('false')",
            "json-next",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    assert_eq!(values.len(), 2);
    assert_eq!(values[0].as_boolean(), Some(false));
    assert!(values[1].is_nil());
}
