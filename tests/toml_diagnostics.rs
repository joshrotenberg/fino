use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::Value;

#[test]
fn real_public_diagnostic_boundaries_keep_layout_metadata_and_error_channels() {
    Runtime::new()
        .unwrap()
        .lua()
        .load(include_str!("fixtures/toml_diagnostics.lua"))
        .set_name("@<toml-diagnostic-corpus>")
        .exec()
        .unwrap();
}

#[test]
fn native_interruption_in_diagnostic_copy_escape_and_path_keeps_identity_and_recovers() {
    for phase in ["prefix", "source", "escape", "path"] {
        let runtime = Runtime::new().unwrap();
        let handle = runtime.interrupt_handle();
        runtime
            .lua()
            .globals()
            .set(
                "stop_diagnostic",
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
        runtime.lua().globals().set("phase", phase).unwrap();
        // Install the byte hook before the lazy engine captures it, then disarm
        // that captured closure before proving same-sized next-call recovery.
        let error = runtime
            .run_source(
                br#"
local byte=string.byte
local byte_active=true
string.byte=function(text,index,...)
  if byte_active and phase=='prefix' and #text==2048 and index==81 then
    prior_effect=1;stop_diagnostic()
  end
  return byte(text,index,...)
end
local toml=require('fino.toml')
local sub,gsub,concat=string.sub,string.gsub,table.concat
local prior=0
local function stop() prior=prior+1;prior_effect=prior;stop_diagnostic() end
string.sub=function(text,first,last)
  if phase=='source' and #text>1000 and last and last-first+1==162 then stop() end
  return sub(text,first,last)
end
string.gsub=function(text,pattern,replacement,...)
  if phase=='escape' and pattern=='[%z\001-\008\011-\031\127]' then stop() end
  return gsub(text,pattern,replacement,...)
end
table.concat=function(parts,...)
  if phase=='path' and parts[2]=='.' then stop() end
  return concat(parts,...)
end
local ok,e=pcall(toml.decode,phase=='path' and 'a.b=1\na.b.c=2' or 'x='..string.rep('a',2048))
string.sub,string.gsub,table.concat=sub,gsub,concat
string.byte=byte
byte_active=false
assert(not ok and (prior==1 or (phase=='prefix' and prior_effect==1)))
observed_error=e
error(e,0)
"#,
                "toml-diagnostic-interruption",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap_err();
        assert!(
            error.downcast_ref::<Interrupted>().is_some(),
            "{phase}: {error}"
        );
        let Value::Error(observed) = runtime
            .lua()
            .globals()
            .get::<Value>("observed_error")
            .unwrap()
        else {
            panic!("{phase}: native error lost its typed value")
        };
        assert!(observed.downcast_ref::<Interrupted>().is_some());
        assert_eq!(
            runtime.lua().globals().get::<i64>("prior_effect").unwrap(),
            1
        );
        runtime
            .run_source(
                b"local t=require('fino.toml');assert(t.decode('x=1').x==1);local v,e=t.decode('x='..string.rep('a',2048));assert(v==nil and e.kind=='decode' and #e.message<=4096)",
                "toml-diagnostic-recovery",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        assert!(!runtime.interrupt_handle().request());
    }
}
