mod inspect;

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use mlua::{Error, Function, Lua, MultiValue, Table, Value, chunk::ChunkMode};

use crate::{
    compiler::{self, ReloadTarget, prompt},
    introspection,
    modules::{self, SourceFiles},
};

/// A source-backed prompt attached to a running module in its host's VM.
/// `workspace` is the actual first value returned by the application.
pub struct Repl {
    lua: Lua,
    entry: Option<PathBuf>,
    exports: Table,
    original_workspace: Option<Table>,
    bindings: Table,
    environment: Table,
    definitions: HashSet<String>,
}

/// Open delimiters need another input line. An evaluated form can return the
/// full range of Luau values, including zero results and trailing nils.
pub enum ReplInput {
    Incomplete,
    /// Inspection, help, or original source, formatted for verbatim display.
    Display(String),
    Values(MultiValue),
}

impl Repl {
    /// Attach to a loaded module, keeping all supplied runtime values by reference.
    pub fn new(
        lua: &Lua,
        entry: &Path,
        exports: Table,
        workspace: Value,
        ctx: Table,
        argv: Table,
    ) -> mlua::Result<Self> {
        let entry = entry.canonicalize()?;
        let environment = modules::environment(lua, &entry, &SourceFiles::for_vm(lua))?;
        let mut repl = Self::in_environment(lua, environment, exports, workspace, ctx, argv)?;
        repl.entry = Some(entry);
        Ok(repl)
    }

    /// Attach a prompt to a module in an application-supplied environment.
    /// Imports use that environment. Disk reload is available in source-backed sessions.
    /// Give host-compiled Luau its own debug names. The `=[fino ` prefix is
    /// reserved for matching Fino closures to their original definitions.
    pub fn in_environment(
        lua: &Lua,
        environment: Table,
        exports: Table,
        workspace: Value,
        ctx: Table,
        argv: Table,
    ) -> mlua::Result<Self> {
        let bindings = lua.create_table()?;
        let original_workspace = workspace.as_table().cloned();
        bindings.raw_set("workspace", workspace)?;
        bindings.raw_set("module", &exports)?;
        bindings.raw_set("ctx", ctx)?;
        bindings.raw_set("argv", argv)?;
        environment.raw_set(prompt::SESSION, &bindings)?;
        environment.raw_set(prompt::EXPORTS, &exports)?;
        Ok(Self {
            lua: lua.clone(),
            entry: None,
            exports,
            original_workspace,
            bindings,
            environment,
            definitions: HashSet::new(),
        })
    }

    /// Evaluate a Fino form, create a persistent binding with `def`, or reload a
    /// named export or workspace method from source. The caller owns I/O and interrupts.
    pub fn eval(&mut self, source: &str) -> mlua::Result<ReplInput> {
        self.eval_input(source)
            .map_err(|error| introspection::remap_runtime_error(&self.lua, error))
    }

    fn eval_input(&mut self, source: &str) -> mlua::Result<ReplInput> {
        let mut exports = Vec::new();
        self.exports.for_each::<Value, Value>(|key, _| {
            if let Value::String(key) = key
                && let Ok(text) = key.to_str()
            {
                exports.push(text.to_owned());
            }
            Ok(())
        })?;
        let input = prompt::compile(
            source,
            self.definitions.iter().map(String::as_str),
            exports.iter().map(String::as_str),
        )
        .map_err(Error::runtime)?;
        let values = match input {
            prompt::Input::Empty => MultiValue::new(),
            prompt::Input::Incomplete => return Ok(ReplInput::Incomplete),
            prompt::Input::Reload(target) => {
                self.reload(&target)?;
                MultiValue::from_vec(vec![Value::String(
                    self.lua.create_string(format!("reloaded {target}"))?,
                )])
            }
            prompt::Input::Expression { code, action } => {
                let chunk_name = introspection::register(
                    &self.lua,
                    "<repl>",
                    "=Fino REPL".to_owned(),
                    &code.definitions,
                    code.runtime_lines(source),
                )?;
                let values: MultiValue = self
                    .lua
                    .load(code.text)
                    .set_mode(ChunkMode::Text)
                    .set_environment(self.environment.clone())
                    .set_name(chunk_name)
                    .call(())?;
                match action {
                    prompt::Action::Evaluate => values,
                    prompt::Action::Inspect => {
                        let value = values.front().unwrap_or(&Value::Nil);
                        return Ok(ReplInput::Display(inspect::inspect(value)?));
                    }
                    prompt::Action::Define(name) => {
                        let value = values.front().cloned().unwrap_or(Value::Nil);
                        self.bindings.raw_set(name.as_str(), &value)?;
                        self.definitions.insert(name);
                        MultiValue::from_vec(vec![value])
                    }
                    prompt::Action::Describe(detail, name) => {
                        let value = values.front().unwrap_or(&Value::Nil);
                        let Value::Function(function) = value else {
                            return Err(Error::runtime(format!(
                                "'{name}' is a {}, expected a function",
                                value.type_name()
                            )));
                        };
                        let text = introspection::describe(&self.lua, function, &name, detail)?;
                        return Ok(ReplInput::Display(text));
                    }
                }
            }
        };
        Ok(ReplInput::Values(values))
    }

    fn reload(&self, target: &ReloadTarget) -> mlua::Result<()> {
        let entry = self.entry.as_deref().ok_or_else(|| {
            Error::runtime(
                "reload requires a source-backed session; rebuild the executable to pick up edits",
            )
        })?;
        if !entry.extension().is_some_and(|ext| ext == "clj") {
            return Err(Error::runtime("reload requires a Fino (.clj) entry file"));
        }
        let (destination, name) = match target {
            ReloadTarget::Export(name) => {
                if !matches!(
                    self.exports.raw_get::<Value>(name.as_str())?,
                    Value::Function(_)
                ) {
                    return Err(Error::runtime(format!(
                        "module has no function export '{name}'"
                    )));
                }
                (self.exports.clone(), name.as_str())
            }
            ReloadTarget::WorkspaceMethod(name) => {
                let Value::Table(workspace) = self.bindings.raw_get::<Value>("workspace")? else {
                    return Err(Error::runtime("reload requires a workspace table"));
                };
                if self
                    .original_workspace
                    .as_ref()
                    .is_none_or(|original| original.to_pointer() != workspace.to_pointer())
                {
                    return Err(Error::runtime(
                        "method reload requires the workspace returned by the entry function",
                    ));
                }
                if !matches!(
                    workspace.raw_get::<Value>(name.as_str())?,
                    Value::Function(_)
                ) {
                    return Err(Error::runtime(format!("workspace has no method '{name}'")));
                }
                (workspace, name.as_str())
            }
        };
        let source = fs::read_to_string(entry)
            .map_err(|error| Error::runtime(format!("{}: {error}", entry.display())))?;
        let loaded = modules::loaded_bindings(&self.lua, entry, &self.exports)?;
        let generated = compiler::compile_reload(entry, &source, target, &loaded);
        crate::InterruptHandle::check_active()?;
        let generated = generated.map_err(Error::runtime)?;
        let env = modules::environment(&self.lua, entry, &SourceFiles::for_vm(&self.lua))?;
        let chunk_name = format!("=reloaded {target} from {}", entry.display());
        let chunk_name = introspection::register(
            &self.lua,
            &entry.to_string_lossy(),
            chunk_name,
            &generated.definitions,
            generated.runtime_lines(&source),
        )?;
        let function: Function = self
            .lua
            .load(generated.text)
            .set_name(chunk_name)
            .set_environment(env)
            .set_mode(ChunkMode::Text)
            .call(())?;
        crate::InterruptHandle::check_active()?;
        let replacement: Function = match target {
            ReloadTarget::Export(_) => function,
            ReloadTarget::WorkspaceMethod(_) => {
                let Value::Function(method) = function.call(&destination)? else {
                    return Err(Error::runtime(format!(
                        "factory for '{target}' must return a function"
                    )));
                };
                method
            }
        };
        crate::InterruptHandle::check_active()?;
        destination.raw_set(name, replacement)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(repl: &mut Repl, input: &str) -> mlua::Result<MultiValue> {
        match repl.eval(input)? {
            ReplInput::Values(values) => Ok(values),
            ReplInput::Incomplete => panic!("unexpected incomplete input: {input}"),
            ReplInput::Display(_) => panic!("unexpected display: {input}"),
        }
    }

    #[test]
    fn prompt_definitions_bind_live_values_without_changing_the_hosts_globals() -> mlua::Result<()>
    {
        let temp = tempfile::tempdir()?;
        let file = temp.path().join("module.clj");
        fs::write(&file, "{:answer 42 :user-name 7}")?;
        let lua = Lua::new();
        let exports = crate::load_module(&lua, &file)?;
        let row = lua.create_table()?;
        let mut repl = Repl::new(
            &lua,
            &file,
            exports.clone(),
            Value::Table(row.clone()),
            lua.create_table()?,
            lua.create_table()?,
        )?;
        assert!(matches!(
            repl.eval("(let [row workspace]")?,
            ReplInput::Incomplete
        ));
        assert!(repl.eval("(let [x 1)}").is_err());
        assert_eq!(
            values(
                &mut repl,
                "(let [__fino_session 1] (rawequal workspace workspace))"
            )?[0],
            Value::Boolean(true)
        );
        values(&mut repl, "(def saved workspace)")?;
        values(&mut repl, "(set! saved.quantity 6)")?;
        assert_eq!(row.raw_get::<u32>("quantity")?, 6);
        exports.raw_set("user-name", 8)?;
        assert_eq!(values(&mut repl, "user-name")?[0], Value::Integer(8));
        values(&mut repl, "(def answer nil)")?;
        assert!(repl.eval("(def answer (error \"bad edit\"))").is_err());
        let result = values(&mut repl, "(unpack [module.answer nil answer] 1 3)")?;
        assert_eq!(
            result.into_vec(),
            vec![Value::Integer(42), Value::Nil, Value::Nil]
        );
        assert!(lua.globals().raw_get::<Value>("saved")?.is_nil());
        Ok(())
    }

    #[test]
    fn prompt_qualified_type_hints_accept_a_stored_import() -> mlua::Result<()> {
        let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/line-total/main.clj");
        let lua = Lua::new();
        let exports = crate::load_module(&lua, &entry)?;
        let row = lua.create_table()?;
        let mut repl = Repl::new(
            &lua,
            &entry,
            exports,
            Value::Table(row),
            lua.create_table()?,
            lua.create_table()?,
        )?;
        values(&mut repl, r#"(def rows (require "./rows"))"#)?;
        values(&mut repl, "(def typed (fn [^rows.Row row] row))")?;
        assert_eq!(
            values(&mut repl, "(rawequal workspace (typed workspace))")?[0],
            Value::Boolean(true)
        );
        Ok(())
    }

    #[test]
    fn source_follows_the_closure_when_the_host_changes_its_environment() -> mlua::Result<()> {
        let lua = Lua::new();
        let mut repl = Repl::in_environment(
            &lua,
            lua.create_table()?,
            lua.create_table()?,
            Value::Nil,
            lua.create_table()?,
            lua.create_table()?,
        )?;
        values(&mut repl, "(def a (fn [] 1))")?;
        values(&mut repl, "(def b (fn [] 2))")?;
        let a = repl.bindings.raw_get::<Function>("a")?;
        assert!(a.set_environment(lua.create_table()?)?);
        lua.gc_collect()?;
        assert_eq!(a.call::<i32>(())?, 1);
        for (name, n) in [("a", 1), ("b", 2)] {
            let ReplInput::Display(text) = repl.eval(&format!("(s {name})"))? else {
                panic!("expected source for {name}")
            };
            assert_eq!(text, format!("<repl>:1:8\n(fn [] {n})"));
        }
        Ok(())
    }

    #[test]
    fn runtime_lines_follow_saved_and_reloaded_functions() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let entry = dir.path().join("entry.clj");
        let source = "(defn fail []\n  (error \"broken\"))\n{:fail fail}";
        fs::write(&entry, source)?;
        let lua = Lua::new();
        let exports = crate::load_module(&lua, &entry)?;
        let mut repl = Repl::new(
            &lua,
            &entry,
            exports,
            Value::Nil,
            lua.create_table()?,
            lua.create_table()?,
        )?;
        repl.eval("(def saved fail)")?;
        fs::write(&entry, format!("\n\n{source}"))?;
        repl.eval("(reload fail)")?;
        fs::remove_file(&entry)?;

        for (expression, line) in [("(saved)", 2), ("(fail)", 4)] {
            let Err(error) = repl.eval(expression) else {
                panic!("{expression} should fail");
            };
            let trace = error.to_string();
            assert!(
                trace.contains(&format!("entry.clj:{line}: broken")),
                "{trace}"
            );
            assert!(trace.contains("<repl>:1:"), "{trace}");
            assert!(!trace.contains("[fino "), "{trace}");
        }
        Ok(())
    }

    #[test]
    fn runtime_lines_track_conditions_bindings_and_wrapped_coroutines() -> mlua::Result<()> {
        let lua = Lua::new();
        let mut repl = Repl::in_environment(
            &lua,
            lua.globals(),
            lua.create_table()?,
            Value::Nil,
            lua.create_table()?,
            lua.create_table()?,
        )?;
        for (source, expected) in [
            (
                "(if\n  (error \"condition\")\n  1 2)",
                "<repl>:2: condition",
            ),
            (
                "(doseq [row\n  (error \"collection\")] row)",
                "<repl>:2: collection",
            ),
            (
                "(each-kv [key value\n  (error \"table\")] [key value])",
                "<repl>:2: table",
            ),
            (
                "(let [first 1\n      second\n      (error \"binding\")]\n  first)",
                "<repl>:3: binding",
            ),
            (
                "((coroutine.wrap (fn []\n  (error \"inside\"))))",
                "<repl>:1: <repl>:2: inside",
            ),
        ] {
            let Err(error) = repl.eval(source) else {
                panic!("{source} should fail");
            };
            let trace = error.to_string();
            assert!(trace.contains(expected), "{trace}");
            assert!(!trace.contains("[fino "), "{trace}");
        }
        Ok(())
    }

    #[test]
    fn removing_a_write_from_disk_cannot_reset_live_module_state() -> mlua::Result<()> {
        let temp = tempfile::tempdir()?;
        let entry = temp.path().join("entry.clj");
        let action = temp.path().join("action.clj");
        fs::write(&action, "{:action (fn [s call] (get call.items 2))}")?;
        fs::write(
            &entry,
            r#"(require-macros "./action" [action])
            (let [n 0 once {} alias once]
                {:main (fn [] (action (set! n 5)))
                 :refresh (fn [] n)
                 :other (fn [] 7)})"#,
        )?;
        let lua = Lua::new();
        let exports = crate::load_module(&lua, &entry)?;
        exports.raw_get::<Function>("main")?.call::<()>(())?;
        let mut repl = Repl::new(
            &lua,
            &entry,
            exports,
            Value::Nil,
            lua.create_table()?,
            lua.create_table()?,
        )?;

        // Even the original macro that produced the write is gone from disk.
        fs::remove_file(action)?;
        for hidden in ["n", "alias"] {
            fs::write(
                &entry,
                format!(
                    "(let [n 0 alias 0]
                {{:main (fn [] nil) :refresh (fn [] n) :other (fn [] {hidden})}})"
                ),
            )?;
            for (command, name) in [("(reload refresh)", "n"), ("(reload other)", hidden)] {
                let Err(error) = repl.eval(command) else {
                    panic!("unexpected success: {command}");
                };
                assert!(
                    error
                        .to_string()
                        .contains(&format!("captured binding '{name}'")),
                    "{error}"
                );
            }
            assert_eq!(values(&mut repl, "(refresh)")?[0], Value::Integer(5));
            assert_eq!(values(&mut repl, "(other)")?[0], Value::Integer(7));
        }
        Ok(())
    }

    #[test]
    fn explicit_reload_picks_up_an_edited_macro_helper() -> mlua::Result<()> {
        let temp = tempfile::tempdir()?;
        let entry = temp.path().join("entry.clj");
        let slot = temp.path().join("slot.clj");
        fs::write(&slot, "2")?;
        fs::write(
            temp.path().join("choose.clj"),
            r#"{:choose (fn [s call] (get call.items (require "./slot")))}"#,
        )?;
        fs::write(
            &entry,
            r#"(require-macros "./choose" [choose])
            {:refresh (fn [x] (choose (+ x 1) (+ x 2)))}"#,
        )?;
        let lua = Lua::new();
        let exports = crate::load_module(&lua, &entry)?;
        let mut repl = Repl::new(
            &lua,
            &entry,
            exports,
            Value::Integer(40),
            lua.create_table()?,
            lua.create_table()?,
        )?;
        assert_eq!(
            values(&mut repl, "(refresh workspace)")?[0],
            Value::Integer(41)
        );
        fs::write(&slot, "3")?;
        values(&mut repl, "(reload module.refresh)")?;
        assert_eq!(
            values(&mut repl, "(refresh workspace)")?[0],
            Value::Integer(42)
        );
        Ok(())
    }
}
