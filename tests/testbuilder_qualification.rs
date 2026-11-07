use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::{Table, Value};

const BUILDER: &str = include_str!("../vendor/testmore/compat/Test/Builder.lua");
const NATIVE: &[u8] = include_bytes!("fixtures/testbuilder_native.lua");

#[test]
fn builder_body_and_output_keep_actual_native_interruption_identity_and_partial_effects() {
    for phase in ["body", "writer"] {
        let runtime = Runtime::new().unwrap();
        let engine: Table = runtime
            .lua()
            .load(BUILDER)
            .set_name("@<qualified-testbuilder>")
            .eval()
            .unwrap();
        let globals = runtime.lua().globals();
        globals.set("engine", engine).unwrap();
        globals.set("phase", phase).unwrap();
        let interrupt = runtime.interrupt_handle();
        globals
            .set(
                "native_stop",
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
                NATIVE,
                "builder-native-interruption",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        assert_eq!(values.len(), 4);
        for value in values.iter().take(2) {
            let Value::Error(error) = value else {
                panic!("native error became an ordinary Lua value")
            };
            assert!(error.downcast_ref::<Interrupted>().is_some());
        }
        globals.set("returned_root", values[2].clone()).unwrap();
        let recovered = runtime
            .run_source(
                br#"
            assert(rawequal(returned_root, qualified_root))
            local fresh = engine.create()
            assert(not rawequal(fresh.data, qualified_root.data) and fresh:current_test() == 0)
            local sink = {write = function(self) return self end}
            fresh:output(sink)
            fresh:failure_output(sink)
            fresh:todo_output(sink)
            fresh:ok(true, 'recovered')
            fresh:done_testing()
            assert(fresh.is_passing and fresh:current_test() == 1)
            return 42
        "#,
                "builder-after-native-interruption",
                ScriptLanguage::Lua,
                &[],
            )
            .unwrap();
        assert_eq!(recovered[0].as_integer(), Some(42));
        assert!(!runtime.interrupt_handle().request());
    }
}
