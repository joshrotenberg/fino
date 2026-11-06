use std::path::Path;

use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::{Function, Table, Value};

fn load_tools(runtime: &Runtime) {
    let values = runtime
        .run_file(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/toml/toml_tools.fnl"),
            &[],
        )
        .unwrap();
    assert_eq!(values.len(), 1);
    runtime
        .lua()
        .globals()
        .set("tools", values[0].clone())
        .unwrap();
    runtime
        .lua()
        .load("assert(package.loaded['fino.toml']==nil and package.loaded['fino._tinytoml']==nil)")
        .exec()
        .unwrap();
}

#[test]
fn real_script_returns_original_editable_values_and_documented_helpers() {
    let runtime = Runtime::new().unwrap();
    let input = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        input.path(),
        b"items=[]\nobject={}\nwhen=2024-02-29\ntext=\"2024-02-29\"",
    )
    .unwrap();
    let values = runtime
        .run_file(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/toml/inspect.fnl"),
            &[input.path().to_string_lossy().into_owned()],
        )
        .unwrap();
    assert_eq!(values.len(), 1);
    let Value::Table(workspace) = &values[0] else {
        panic!("missing live workspace")
    };
    let value: Table = workspace.get("value").unwrap();
    let temporal: Table = value.get("when").unwrap();
    temporal.set("text", "2020-02-29").unwrap();
    runtime
        .lua()
        .globals()
        .set("workspace", workspace.clone())
        .unwrap();
    runtime
        .run_source(
            br#"
      local original=workspace.value
      local text,failure=workspace.encode();assert(text and failure==nil)
      local t=require('fino.toml');local decoded=t.decode(text)
      assert(decoded.when.text=='2020-02-29' and decoded.text=='2024-02-29')
      assert(rawequal(original,workspace.value))
      workspace.value={replacement=false}
      assert(t.decode((assert(workspace.encode()))).replacement==false)
      workspace.value=original
      original.items.invalid=1
      local text,e=workspace.encode();assert(text==nil and e.kind=='encode')
      original.items.invalid=nil
      assert(workspace.encode())
    "#,
            "toml-workspace-live",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    let repl: Table = runtime.lua().globals().get("repl").unwrap();
    let help: Table = repl
        .get::<Function>("help")
        .unwrap()
        .call(workspace.get::<Function>("encode").unwrap())
        .unwrap();
    assert!(
        help.get::<String>("text")
            .unwrap()
            .contains("current workspace value")
    );
    assert_eq!(value.get::<Table>("when").unwrap(), temporal);
}

#[test]
fn file_ownership_failures_and_usage_errors_preserve_effects_and_error_values() {
    let runtime = Runtime::new().unwrap();
    load_tools(&runtime);
    runtime
        .lua()
        .load(
            r#"
      local original=io.open
      local calls,closes=0,0
      local marker=setmetatable({}, {__tostring=function() error('STRINGIFIED') end})
      io.open=function(path,mode)
        calls=calls+1;assert(path=='literal --help' and mode=='rb')
        return nil,'native open failure',13
      end
      local v,e=tools.read('literal --help')
      assert(v==nil and e.kind=='read' and e.operation=='open' and e.path=='literal --help'
        and e.message=='native open failure' and e.code==13)
      for _,args in ipairs({{}, {42}, {'',nil}, {'ok','extra'}}) do
        assert(not pcall(tools.read,table.unpack(args)))
      end
      assert(calls==1)
      io.open=function()
        return {read=function(_,n) assert(n==16*1024*1024+1);return nil,'native read failure',5 end,
          close=function() closes=closes+1;return nil,'native close failure',9 end}
      end
      v,e=tools.read('x')
      assert(v==nil and e.operation=='read' and e.code==5)
      assert(e['close-message']=='native close failure' and e['close-code']==9 and closes==1)
      io.open=function()
        return {read=function() return 'x=1' end,
          close=function() return nil,'close before decode failed',9 end}
      end
      v,e=tools.read('x');assert(v==nil and e.operation=='close' and e.code==9)
      io.open=function()
        return {read=function() error(marker,0) end,
          close=function() closes=closes+1;error('secondary close error',0) end}
      end
      local ok,err=pcall(tools.read,'x')
      assert(not ok and rawequal(err,marker) and closes==2)
      io.open=function()
        return {read=function() return 'x=1' end,
          close=function() closes=closes+1;error(marker,0) end}
      end
      ok,err=pcall(tools.read,'x');assert(not ok and rawequal(err,marker) and closes==3)
      assert(package.loaded['fino.toml']==nil and package.loaded['fino._tinytoml']==nil)
      io.open=function()
        return {read=function() return nil end,close=function() closes=closes+1;return true end}
      end
      assert(select('#',tools.read('empty'))==2)
      v,e=tools.read('empty');assert(type(v.value)=='table' and next(v.value)==nil and e==nil)
      io.open=original
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn actual_native_read_interruption_attempts_close_and_stays_typed() {
    let runtime = Runtime::new().unwrap();
    load_tools(&runtime);
    let handle = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "stop_read",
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
      local original=io.open
      closed=0
      io.open=function()
        return {read=stop_read,close=function() closed=closed+1;return true end}
      end
      local ok,e=pcall(tools.read,'virtual-file')
      io.open=original;assert(not ok);observed_error=e;error(e,0)
    "#,
            "toml-workspace-interrupt",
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
        panic!("lost native read error")
    };
    assert!(observed.downcast_ref::<Interrupted>().is_some());
    assert_eq!(runtime.lua().globals().get::<u32>("closed").unwrap(), 1);
    runtime.run_source(b"assert(package.loaded['fino.toml']==nil); return tools.read('a definitely absent TOML file')", "toml-workspace-after", ScriptLanguage::Lua, &[]).unwrap();
}
