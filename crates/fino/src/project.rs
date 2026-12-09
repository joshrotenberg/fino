use std::{
    collections::{BTreeMap, HashSet},
    fmt::Display,
    fs, io,
    path::{Component, Path, PathBuf},
};

use serde::Deserialize;

const MANIFEST: &str = "fino.toml";

pub(super) fn escape_line(line: &str) -> String {
    let mut text = String::with_capacity(line.len());
    for ch in line.chars() {
        if needs_escape(ch) {
            text.extend(ch.escape_default());
        } else {
            text.push(ch);
        }
    }
    text
}

fn needs_escape(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}')
}

fn diagnostic(path: &Path, error: impl Display) -> String {
    format!(
        "{}: {}",
        escape_line(&path.to_string_lossy()),
        escape_line(&error.to_string())
    )
}

fn parse_error(path: &Path, source: &str, error: toml::de::Error) -> String {
    // The parser's formatted error echoes the source line. Use its span
    // to report the location and escape the message as a single line.
    let mut message = String::from("TOML parse error");
    if let Some(before) = error.span().and_then(|span| source.get(..span.start)) {
        let line = before.bytes().filter(|&byte| byte == b'\n').count() + 1;
        let column = before
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count()
            + 1;
        message.push_str(&format!(" at line {line}, column {column}"));
    }
    diagnostic(path, format!("{message}: {}", error.message()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    tasks: BTreeMap<String, Task>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Task {
    pub description: Option<String>,
    #[serde(default)]
    depends: Vec<String>,
    pub file: Option<PathBuf>,
    pub task: Option<String>,
}

pub(super) struct Project {
    manifest_path: PathBuf,
    pub tasks: BTreeMap<String, Task>,
}

impl Project {
    pub fn discover(cwd: &Path) -> Result<Self, String> {
        match Self::find_manifest(cwd)? {
            Some(path) => Self::read(&path),
            None => Err(format!(
                "no {MANIFEST} found at or above {}",
                escape_line(&cwd.to_string_lossy())
            )),
        }
    }

    pub fn find_manifest(cwd: &Path) -> Result<Option<PathBuf>, String> {
        for directory in cwd.ancestors() {
            let path = directory.join(MANIFEST);
            match fs::symlink_metadata(&path) {
                Ok(_) => return Ok(Some(path)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(diagnostic(&path, error)),
            }
        }
        Ok(None)
    }

    fn read(path: &Path) -> Result<Self, String> {
        let manifest_path = path
            .canonicalize()
            .map_err(|error| diagnostic(path, error))?;
        Self::read_manifest(path, manifest_path)
    }

    fn read_manifest(path: &Path, manifest_path: PathBuf) -> Result<Self, String> {
        if !fs::metadata(&manifest_path)
            .map_err(|error| diagnostic(path, error))?
            .is_file()
        {
            return Err(diagnostic(path, "expected a regular manifest file"));
        }
        let source = fs::read_to_string(&manifest_path).map_err(|error| diagnostic(path, error))?;
        let manifest: Manifest =
            toml::from_str(&source).map_err(|error| parse_error(path, &source, error))?;
        if manifest.version != 1 {
            return Err(diagnostic(
                path,
                format!("expected manifest version 1, found {}", manifest.version),
            ));
        }
        for (name, task) in &manifest.tasks {
            let invalid = |message: &str| diagnostic(path, format!("task {name:?}: {message}"));
            if name.is_empty() || name.chars().any(needs_escape) {
                return Err(invalid(
                    "name must be nonempty and contain no control characters or line breaks",
                ));
            }
            if let Some(file) = &task.file {
                if file.as_os_str().is_empty()
                    || matches!(
                        file.components().next(),
                        Some(Component::RootDir | Component::Prefix(_))
                    )
                {
                    return Err(invalid("file must be a nonempty relative path"));
                }
            } else {
                if task.task.is_some() {
                    return Err(invalid("a named task export requires file"));
                }
                if task.depends.is_empty() {
                    return Err(invalid("a task group requires dependencies"));
                }
            }
            if task.task.as_deref() == Some("") {
                return Err(invalid("task export name must be nonempty"));
            }
        }
        Ok(Self {
            manifest_path,
            tasks: manifest.tasks,
        })
    }

    pub fn manifest_path(&self) -> &Path {
        &self.manifest_path
    }

    pub fn reload(&self) -> Result<Self, String> {
        Self::read_manifest(&self.manifest_path, self.manifest_path.clone())
    }

    pub fn root(&self) -> &Path {
        self.manifest_path
            .parent()
            .expect("manifest has a directory")
    }

    /// Walk the selected task's dependencies in declaration order. Finish
    /// planning before any task file is loaded.
    pub fn plan(&self, selected: &str) -> Result<Vec<(&str, &Task)>, String> {
        let (name, task) = self.tasks.get_key_value(selected).ok_or_else(|| {
            diagnostic(
                &self.manifest_path,
                format!("unknown project task {selected:?}"),
            )
        })?;
        let mut pending = vec![(name.as_str(), task.depends.iter())];
        let mut active = HashSet::from([name.as_str()]);
        let mut finished = HashSet::new();
        let mut ordered = Vec::new();
        while let Some((name, dependencies)) = pending.last_mut() {
            let Some(next) = dependencies.next() else {
                let name = *name;
                pending.pop();
                active.remove(name);
                finished.insert(name);
                ordered.push((name, &self.tasks[name]));
                continue;
            };
            let next = next.as_str();
            if finished.contains(next) {
                continue;
            }
            let task = self.tasks.get(next).ok_or_else(|| {
                diagnostic(
                    &self.manifest_path,
                    format!("task {name:?} depends on unknown task {next:?}"),
                )
            })?;
            if !active.insert(next) {
                let cycle = pending
                    .iter()
                    .map(|(name, _)| *name)
                    .skip_while(|name| *name != next)
                    .chain([next])
                    .collect::<Vec<_>>()
                    .join(" -> ");
                return Err(diagnostic(
                    &self.manifest_path,
                    format!("task dependency cycle: {cycle}"),
                ));
            }
            pending.push((next, task.depends.iter()));
        }
        Ok(ordered)
    }
}
