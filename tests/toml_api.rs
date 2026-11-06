use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::{Function, Table, Value};

#[test]
fn public_api_corpus_runs_in_embedded_lua() {
    Runtime::new()
        .unwrap()
        .lua()
        .load(include_str!("fixtures/toml_api.lua"))
        .exec()
        .unwrap();
}

#[test]
fn lazy_modules_are_cached_per_vm_and_metadata_describes_original_functions() {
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
    let module: Table = runtime
        .lua()
        .load(
            r#"
        assert(package.loaded['fino.toml']==nil and package.loaded['fino._tinytoml']==nil)
        local t=require('fino.toml'); assert(rawequal(t,require('fino.toml')))
        return t
    "#,
        )
        .eval()
        .unwrap();
    let repl: Table = runtime.lua().globals().get("repl").unwrap();
    for (name, description) in [
        ("decode", "one complete UTF-8 TOML document"),
        ("encode", "raw validated object snapshot"),
        ("array", "ordinary Lua array"),
        ("object", "string-keyed TOML object"),
        ("temporal", "editable plain kind/text"),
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
    assert!(
        Runtime::new()
            .unwrap()
            .lua()
            .load(
                "return package.loaded['fino.toml']==nil and package.loaded['fino._tinytoml']==nil"
            )
            .eval::<bool>()
            .unwrap()
    );
}

#[test]
fn unexpected_error_values_including_strings_are_never_classified_by_text() {
    Runtime::new()
        .unwrap()
        .lua()
        .load(
            r#"
        local t=require('fino.toml'); local engine=require('fino._tinytoml')
        local hooks=0
        local marker=setmetatable({}, {__tostring=function() hooks=hooks+1;error('STRINGIFIED') end,
          __index=function() hooks=hooks+1;error('GETTER') end})
        for _,name in ipairs({'parse','encode','temporal_copy'}) do
          local original=engine[name]
          for _,value in ipairs({marker,false,42,'Unable to determine type of value',
              'TOML string input exceeds max_filesize byte limit'}) do
            engine[name]=function() error(value,0) end
            local ok,e=pcall(function()
              if name=='parse' then return t.decode('x=1') end
              if name=='encode' then return t.encode({x=1}) end
              return t.encode({x=t.temporal('date-local','2024-02-29')})
            end)
            assert(not ok and rawequal(e,value) and hooks==0)
          end
          engine[name]=original
        end
        assert(t.decode('x=1').x==1)
        local original=string.format
        string.format=function() error('unexpected native formatter string',0) end
        local ok,e=pcall(t.encode,{x=0.5})
        string.format=original
        assert(not ok and e=='unexpected native formatter string')
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn native_parser_cancellation_survives_public_failure_boundary_and_recovers() {
    let runtime = Runtime::new().unwrap();
    let handle = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "stop_toml",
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
        local original=string.byte
        trigger_toml=false
        string.byte=function(...)
          if trigger_toml then prior_effect=true;stop_toml() end
          return original(...)
        end
        t=require('fino.toml')
        string.byte=original
    "#,
        )
        .exec()
        .unwrap();
    let error = runtime
        .run_source(
            br#"
        trigger_toml=true
        local ok,e=pcall(t.decode,'x=1')
        trigger_toml=false;assert(not ok);observed_error=e;error(e,0)
    "#,
            "toml-api-interrupt",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    let Value::Error(observed) = runtime
        .lua()
        .globals()
        .get::<Value>("observed_error")
        .unwrap()
    else {
        panic!("native error was normalized")
    };
    assert!(observed.downcast_ref::<Interrupted>().is_some());
    assert!(runtime.lua().globals().get::<bool>("prior_effect").unwrap());
    let values = runtime
        .run_source(
            b"return t.decode('x=false')",
            "toml-api-after",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    assert_eq!(values.len(), 2);
    assert!(values[1].is_nil());
    let Value::Table(doc) = &values[0] else {
        panic!("missing live document")
    };
    doc.set("edited", true).unwrap();
    assert!(!doc.get::<bool>("x").unwrap());
}

#[test]
fn native_encoder_cancellation_survives_both_protected_calls() {
    let runtime = Runtime::new().unwrap();
    let handle = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "stop_toml",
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
        t=require('fino.toml')
        local original=string.format;string.format=stop_toml
        prior_effect={kept=true}
        local ok,e=pcall(t.encode,{x=0.5})
        string.format=original;assert(not ok);observed_error=e;error(e,0)
    "#,
            "toml-api-encode-interrupt",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    let Value::Error(observed) = runtime
        .lua()
        .globals()
        .get::<Value>("observed_error")
        .unwrap()
    else {
        panic!("native encoder error was normalized")
    };
    assert!(observed.downcast_ref::<Interrupted>().is_some());
    runtime
        .run_source(
            b"assert(prior_effect.kept); return t.encode({x=1.0})",
            "toml-api-encode-after",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
}
