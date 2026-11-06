//! Explicit executable-project loading, separate from the static TOML API.
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use mlua::{Function, MultiValue, Table, Value};

use crate::project::{identifier, resolve_paths};
use crate::{InterruptHandle, Runtime, ScriptLanguage};

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// Format selected by filename, before resolving a file symlink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectFormat {
    Toml,
    Fennel,
}

/// A resolved project file. Selection performs filesystem inspection only:
/// no parsing, VM construction, configuration evaluation or task calls.
#[derive(Clone, Debug)]
pub struct ProjectFile {
    manifest: PathBuf,
    format: ProjectFormat,
}

impl ProjectFile {
    /// Select exactly a file, or the sole fino.fnl/fino.toml in a directory.
    /// Both names in one directory are an error; explicitly select a file.
    pub fn select(path: &Path) -> io::Result<Self> {
        let path = if path.is_dir() {
            Self::candidate(path)?.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "no fino.fnl or fino.toml in selected directory",
                )
            })?
        } else {
            path.to_path_buf()
        };
        Self::from_file(&path)
    }

    fn from_file(path: &Path) -> io::Result<Self> {
        let format = if path.extension().is_some_and(|s| s == "fnl") {
            ProjectFormat::Fennel
        } else {
            ProjectFormat::Toml
        };
        let manifest = std::fs::canonicalize(path)
            .map_err(|e| io::Error::new(e.kind(), format!("project {}: {e}", path.display())))?;
        if !manifest.is_file() {
            return Err(invalid(format!(
                "project {} is not a regular file",
                manifest.display()
            )));
        }
        Ok(Self { manifest, format })
    }

    fn candidate(directory: &Path) -> io::Result<Option<PathBuf>> {
        let mut found = None;
        for name in ["fino.fnl", "fino.toml"] {
            let path = directory.join(name);
            match std::fs::symlink_metadata(&path) {
                Ok(_) => {
                    if found.is_some() {
                        return Err(invalid(format!(
                            "ambiguous project in {}: select fino.fnl or fino.toml explicitly with --project",
                            directory.display()
                        )));
                    }
                    found = Some(path);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(found)
    }

    /// Walk to the nearest candidate directory; invalid/ambiguous candidates
    /// fail there, rather than falling back to another format or parent.
    pub fn discover(directory: &Path) -> io::Result<Self> {
        let directory = std::fs::canonicalize(directory)?;
        if !directory.is_dir() {
            return Err(invalid("project discovery needs a directory"));
        }
        for ancestor in directory.ancestors() {
            if let Some(path) = Self::candidate(ancestor)? {
                return Self::from_file(&path);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no fino.fnl or fino.toml found; use --project PATH",
        ))
    }

    pub fn manifest(&self) -> &Path {
        &self.manifest
    }
    pub fn format(&self) -> ProjectFormat {
        self.format
    }

    /// Evaluate Fennel explicitly in this runtime, then validate raw metadata.
    /// Top-level code/macros may have effects; task functions are not invoked.
    /// Restores global arg on success, validation failure and interruption.
    /// Does not configure persistent roots: call FennelProject::configure next.
    pub fn load_fennel<'r>(&self, runtime: &'r Runtime) -> mlua::Result<FennelProject<'r>> {
        if self.format != ProjectFormat::Fennel {
            return Err(mlua::Error::external(
                "Fennel loading requires a .fnl project selection",
            ));
        }
        let interrupt = runtime.interrupt_handle();
        let _operation = interrupt.enter();
        let globals = runtime.lua().globals();
        let previous: Value = globals.raw_get("arg")?;
        let result = runtime
            .run_file_with_language(&self.manifest, ScriptLanguage::Fennel, &[])
            .and_then(|values| {
                FennelProject::validate(runtime, self.manifest.clone(), values, &interrupt)
            });
        let restored = globals.raw_set("arg", previous);
        match result {
            Err(error) => Err(error),
            Ok(project) => {
                restored?;
                Ok(project)
            }
        }
    }
}

/// Snapshotted display metadata and the original function value. Reading these
/// does not dispatch task bodies or initialize their optional dependencies.
#[derive(Debug)]
pub struct FennelTask {
    pub description: String,
    pub args: Vec<String>,
    function: Function,
}

impl FennelTask {
    pub fn function(&self) -> &Function {
        &self.function
    }
}

/// A validated live project bound to its evaluator. Invoke/configure accept no
/// replacement Runtime, so the handle cannot dispatch its closures in another VM.
/// Original config mutation does not replace validated dispatch metadata/functions.
///
/// ```no_run
/// use fino::{ProjectFile, Runtime};
/// use std::path::Path;
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let runtime = Runtime::new()?;
/// let file = ProjectFile::select(Path::new("fino.fnl"))?; // no evaluation
/// let project = file.load_fennel(&runtime)?; // config setup, not task dispatch
/// let hello = project.task("hello")?;
/// let _function = hello.function(); // original callable, without invoking it
/// project.configure()?;
/// let results = project.invoke("hello", &["Ada".into()])?;
/// // Retain/inspect actual results in this Runtime; no automatic printing.
/// # let _ = results;
/// # Ok(()) }
/// ```
pub struct FennelProject<'r> {
    runtime: &'r Runtime,
    manifest: PathBuf,
    paths: Vec<PathBuf>,
    macro_paths: Vec<PathBuf>,
    tasks: BTreeMap<String, FennelTask>,
    config: Table,
}

impl<'r> FennelProject<'r> {
    /// Explicit file selection and runtime loading; no implicit discovery.
    pub fn load(runtime: &'r Runtime, path: &Path) -> mlua::Result<Self> {
        ProjectFile::select(path)
            .map_err(mlua::Error::external)?
            .load_fennel(runtime)
    }

    fn validate(
        runtime: &'r Runtime,
        manifest: PathBuf,
        values: MultiValue,
        interrupt: &InterruptHandle,
    ) -> mlua::Result<Self> {
        interrupt.check()?;
        if values.len() != 1 {
            return Err(mlua::Error::external(
                "Fennel project must return exactly one plain table",
            ));
        }
        let config = plain_table(values.into_iter().next().unwrap(), "project")?;
        fields(
            &config,
            &["version", "paths", "macro-paths", "tasks"],
            "project",
            interrupt,
        )?;
        if !matches!(
            config.raw_get::<Value>("version")?,
            Value::Integer(1) | Value::Number(1.0)
        ) {
            return Err(mlua::Error::external("project version must be 1"));
        }
        let relative = match config.raw_get::<Value>("paths")? {
            Value::Nil => vec![".".into()],
            value => strings(value, "paths", interrupt)?,
        };
        let macros = match config.raw_get::<Value>("macro-paths")? {
            Value::Nil => relative.clone(),
            value => strings(value, "macro-paths", interrupt)?,
        };
        let root = manifest.parent().expect("resolved file has a parent");
        let resolve = |paths: Vec<String>| {
            resolve_paths(
                root,
                &paths.into_iter().map(PathBuf::from).collect::<Vec<_>>(),
            )
            .map_err(mlua::Error::external)
        };
        let paths = resolve(relative)?;
        let macro_paths = resolve(macros)?;
        let mut tasks = BTreeMap::new();
        if let value @ Value::Table(_) = config.raw_get::<Value>("tasks")? {
            let registry = plain_table(value, "tasks")?;
            for entry in registry.pairs::<Value, Value>() {
                interrupt.check()?;
                let (key, value) = entry?;
                let name = string(key, "task name")?;
                if !identifier(&name) {
                    return Err(mlua::Error::external("invalid task name"));
                }
                let task = plain_table(value, "task descriptor")?;
                fields(
                    &task,
                    &["run", "description", "args"],
                    "task descriptor",
                    interrupt,
                )?;
                let function = match task.raw_get::<Value>("run")? {
                    Value::Function(f) => f,
                    _ => return Err(mlua::Error::external("task run must be a function")),
                };
                let description = match task.raw_get::<Value>("description")? {
                    Value::Nil => String::new(),
                    value => string(value, "task description")?,
                };
                let args = match task.raw_get::<Value>("args")? {
                    Value::Nil => vec![],
                    value => strings(value, "task args", interrupt)?,
                };
                if description.chars().any(char::is_control)
                    || args
                        .iter()
                        .any(|s| s.is_empty() || s.chars().any(char::is_control))
                {
                    return Err(mlua::Error::external("invalid task display metadata"));
                }
                tasks.insert(
                    name,
                    FennelTask {
                        description,
                        args,
                        function,
                    },
                );
            }
        } else if !config.raw_get::<Value>("tasks")?.is_nil() {
            return Err(mlua::Error::external("tasks must be a plain table"));
        }
        interrupt.check()?;
        Ok(Self {
            runtime,
            manifest,
            paths,
            macro_paths,
            tasks,
            config,
        })
    }

    pub fn manifest(&self) -> &Path {
        &self.manifest
    }
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
    pub fn macro_paths(&self) -> &[PathBuf] {
        &self.macro_paths
    }
    pub fn config(&self) -> &Table {
        &self.config
    }
    pub fn tasks(&self) -> &BTreeMap<String, FennelTask> {
        &self.tasks
    }
    pub fn task(&self, name: &str) -> mlua::Result<&FennelTask> {
        self.tasks
            .get(name)
            .ok_or_else(|| mlua::Error::external(format!("unknown task: {name}")))
    }
    /// Install validated persistent paths without clearing caches or changing cwd.
    pub fn configure(&self) -> mlua::Result<()> {
        self.runtime
            .configure_module_roots(&self.paths, &self.macro_paths)
    }
    /// Dispatch the retained function through protected execution. Configure
    /// first; returns are original values, not copies or automatic output.
    pub fn invoke(&self, name: &str, args: &[String]) -> mlua::Result<MultiValue> {
        self.runtime
            .run_function(&self.task(name)?.function, &format!("<task:{name}>"), args)
    }
}

fn plain_table(value: Value, label: &str) -> mlua::Result<Table> {
    match value {
        Value::Table(table) if table.metatable().is_none() => Ok(table),
        _ => Err(mlua::Error::external(format!(
            "{label} must be a plain table"
        ))),
    }
}

fn string(value: Value, label: &str) -> mlua::Result<String> {
    match value {
        Value::String(s) => Ok(s.to_str()?.to_owned()),
        _ => Err(mlua::Error::external(format!("{label} must be a string"))),
    }
}

fn fields(
    table: &Table,
    allowed: &[&str],
    label: &str,
    interrupt: &InterruptHandle,
) -> mlua::Result<()> {
    for entry in table.pairs::<Value, Value>() {
        interrupt.check()?;
        let (key, _) = entry?;
        let key = string(key, label)?;
        if !allowed.contains(&key.as_str()) {
            return Err(mlua::Error::external(format!(
                "unknown {label} field: {key:?}"
            )));
        }
    }
    Ok(())
}

fn strings(value: Value, label: &str, interrupt: &InterruptHandle) -> mlua::Result<Vec<String>> {
    let table = plain_table(value, label)?;
    let length = table.raw_len();
    let mut count = 0;
    for entry in table.pairs::<Value, Value>() {
        interrupt.check()?;
        let (key, _) = entry?;
        if !matches!(key, Value::Integer(i) if i > 0 && (i as u64) <= length as u64) {
            return Err(mlua::Error::external(format!(
                "{label} must be a dense string array"
            )));
        }
        count += 1;
    }
    if count != length {
        return Err(mlua::Error::external(format!(
            "{label} must be a dense string array"
        )));
    }
    (1..=length)
        .map(|i| {
            interrupt.check()?;
            string(table.raw_get(i)?, label)
        })
        .collect()
}
