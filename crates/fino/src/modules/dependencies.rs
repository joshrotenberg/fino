use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
};

use serde::Deserialize;

const MANIFEST: &str = "fino.modules.toml";

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    #[serde(default)]
    packages: BTreeMap<String, Package>,
    #[serde(default)]
    aliases: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    root: PathBuf,
    #[serde(default)]
    untyped: bool,
}

struct PackageScope {
    directory: Option<PathBuf>,
    entry: Option<PathBuf>,
    untyped: bool,
}

impl PackageScope {
    fn contains(&self, path: &Path) -> bool {
        self.entry.as_deref() == Some(path)
            || self
                .directory
                .as_ref()
                .is_some_and(|root| path.starts_with(root))
    }
}

pub(super) struct Dependencies {
    pub path: PathBuf,
    manifest: Manifest,
    scopes: Vec<PackageScope>,
}

fn segment(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn dotted(name: &str) -> bool {
    name.split('.').all(segment)
}

pub(super) enum Target<'a> {
    Alias(&'a str),
    Package(&'a Path),
}

impl Dependencies {
    pub fn discover(entry: &Path) -> Result<Option<Self>, String> {
        for directory in entry.parent().into_iter().flat_map(Path::ancestors) {
            let path = directory.join(MANIFEST);
            match fs::metadata(&path) {
                Ok(metadata) if metadata.is_file() => {
                    let text = fs::read_to_string(&path)
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                    return Self::parse(path, &text).map(Some);
                }
                Ok(_) => return Err(format!("{}: expected a regular file", path.display())),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => return Err(format!("{}: {error}", path.display())),
            }
        }
        Ok(None)
    }

    fn parse(path: PathBuf, text: &str) -> Result<Self, String> {
        let invalid = |message: &str| format!("{}: {message}", path.display());
        let manifest: Manifest = toml::from_str(text).map_err(|error| invalid(error.message()))?;
        for (name, package) in &manifest.packages {
            let root = &package.root;
            if !segment(name)
                || root.as_os_str().is_empty()
                || matches!(
                    root.components().next(),
                    Some(Component::Prefix(_) | Component::RootDir)
                )
            {
                return Err(invalid(&format!(
                    "package {name:?} requires a module prefix and a relative source root"
                )));
            }
        }
        for (name, target) in &manifest.aliases {
            if !dotted(name)
                || !(target.starts_with("./")
                    || target.starts_with("../")
                    || crate::stdlib::Module::named(target).is_some())
            {
                return Err(invalid(&format!(
                    "alias {name:?} requires a dotted name and a relative path or Fino namespace"
                )));
            }
        }
        let base = path.parent().expect("manifest directory");
        let scopes = manifest
            .packages
            .iter()
            .map(|(name, package)| {
                let root = base.join(&package.root).join(name);
                PackageScope {
                    directory: root.canonicalize().ok().filter(|path| path.is_dir()),
                    entry: root
                        .with_extension("lua")
                        .canonicalize()
                        .ok()
                        .filter(|path| path.is_file()),
                    untyped: package.untyped,
                }
            })
            .collect();
        Ok(Self {
            path,
            manifest,
            scopes,
        })
    }

    pub fn untyped(&self, path: &Path) -> bool {
        let mut matches = self
            .scopes
            .iter()
            .filter(|scope| scope.contains(path))
            .peekable();
        matches.peek().is_some() && matches.all(|scope| scope.untyped)
    }

    pub fn target(&self, spec: &str) -> Option<Target<'_>> {
        if !dotted(spec) {
            return None;
        }
        if let Some(alias) = self.manifest.aliases.get(spec) {
            return Some(Target::Alias(alias));
        }
        self.manifest
            .packages
            .get(spec.split('.').next()?)
            .map(|package| Target::Package(&package.root))
    }
}
