//! Data-only project discovery and ordinary module-function tasks.
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::Runtime;

/// Static metadata. Reading it never loads the task's module or calls its body.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub module: String,
    pub function: String,
    #[serde(default)]
    pub description: String,
    /// Display labels only; arguments remain positional strings without coercion.
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Manifest {
    version: u32,
    #[serde(default = "default_paths")]
    paths: Vec<PathBuf>,
    macro_paths: Option<Vec<PathBuf>>,
    #[serde(default)]
    tasks: BTreeMap<String, Task>,
}

fn default_paths() -> Vec<PathBuf> {
    vec![PathBuf::from(".")]
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn identifier(value: &str) -> bool {
    let mut bytes = value.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// A validated `fino.toml`. Paths are rooted at the resolved manifest's parent;
/// missing dependency directories are allowed for static help/discovery.
#[derive(Debug)]
pub struct Project {
    manifest: PathBuf,
    paths: Vec<PathBuf>,
    macro_paths: Vec<PathBuf>,
    tasks: BTreeMap<String, Task>,
}

impl Project {
    /// Load exactly this file, or `fino.toml` inside an explicitly selected directory.
    pub fn load(path: &Path) -> io::Result<Self> {
        let path = if path.is_dir() {
            path.join("fino.toml")
        } else {
            path.to_path_buf()
        };
        let manifest = std::fs::canonicalize(&path)
            .map_err(|e| io::Error::new(e.kind(), format!("project {}: {e}", path.display())))?;
        if !manifest.is_file() {
            return Err(invalid(format!(
                "project {} is not a regular file",
                manifest.display()
            )));
        }
        let source = std::fs::read_to_string(&manifest).map_err(|e| {
            io::Error::new(e.kind(), format!("project {}: {e}", manifest.display()))
        })?;
        let data: Manifest = toml::from_str(&source)
            .map_err(|e| invalid(format!("project {}: {e}", manifest.display())))?;
        if data.version != 1 {
            return Err(invalid("project version must be 1"));
        }
        for (name, task) in &data.tasks {
            if !identifier(name)
                || !task.module.split('.').all(identifier)
                || task.function.is_empty()
                || task.function.chars().any(char::is_control)
                || task.description.chars().any(char::is_control)
                || task
                    .args
                    .iter()
                    .any(|arg| arg.is_empty() || arg.chars().any(char::is_control))
            {
                return Err(invalid(format!("invalid task metadata: {name:?}")));
            }
        }
        let root = manifest.parent().expect("canonical file has a parent");
        let resolve = |paths: &[PathBuf]| -> io::Result<Vec<PathBuf>> {
            paths
                .iter()
                .map(|path| {
                    if path.as_os_str().is_empty() || path.is_absolute() {
                        return Err(invalid(
                            "project module paths must be nonempty relative directories",
                        ));
                    }
                    let path = root.join(path);
                    if path.to_str().is_none() {
                        return Err(invalid("project module paths must be valid UTF-8"));
                    }
                    Ok(path)
                })
                .collect()
        };
        let paths = resolve(&data.paths)?;
        let macro_paths = resolve(data.macro_paths.as_deref().unwrap_or(&data.paths))?;
        Ok(Self {
            manifest,
            paths,
            macro_paths,
            tasks: data.tasks,
        })
    }

    /// Find the nearest `fino.toml` walking from this directory to filesystem root.
    /// An invalid nearest manifest is an error, never a reason to try its parent.
    pub fn discover(directory: &Path) -> io::Result<Self> {
        let directory = std::fs::canonicalize(directory)?;
        for ancestor in directory.ancestors() {
            let path = ancestor.join("fino.toml");
            match std::fs::symlink_metadata(&path) {
                Ok(_) => {
                    if !path.is_file() {
                        return Err(invalid(format!(
                            "project {} is not a regular file",
                            path.display()
                        )));
                    }
                    return Self::load(&path);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no fino.toml found; use --project PATH",
        ))
    }

    pub fn manifest(&self) -> &Path {
        &self.manifest
    }

    /// Ordered module directories. Require caches/preloads and script-local roots
    /// keep precedence; these precede ordinary ambient runtime paths.
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub fn macro_paths(&self) -> &[PathBuf] {
        &self.macro_paths
    }

    /// Sorted static descriptions; no VM or runtime capabilities are involved.
    pub fn tasks(&self) -> &BTreeMap<String, Task> {
        &self.tasks
    }

    pub fn task(&self, name: &str) -> io::Result<&Task> {
        self.tasks
            .get(name)
            .ok_or_else(|| invalid(format!("unknown task: {name}")))
    }

    /// Set persistent project roots before running scripts/tasks or admitting a
    /// session. Does not load modules, change cwd, clear caches or run startup.
    pub fn configure(&self, runtime: &Runtime) -> mlua::Result<()> {
        runtime.configure_module_roots(&self.paths, &self.macro_paths)
    }

    /// Invoke a selected ordinary table-exported function with positional strings.
    /// Module initialization and task effects run only here. Configure this project
    /// first; returns are the original Lua values, including exact nil arity.
    pub fn invoke(
        &self,
        runtime: &Runtime,
        name: &str,
        args: &[String],
    ) -> mlua::Result<mlua::MultiValue> {
        let task = self.task(name).map_err(mlua::Error::external)?;
        runtime.run_task(
            &task.module,
            &task.function,
            &format!("<task:{name}>"),
            args,
        )
    }
}
