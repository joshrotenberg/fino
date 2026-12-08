//! Build a private, bounded snapshot for one packed run. Only source modules
//! participate in import discovery. Data files are explicit caller selections.
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

use rustix::fs::{Mode, OFlags, open, openat};

use super::{Language, Run};

const MAX_FILES: usize = 256;
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SOURCE: usize = 1024 * 1024;

fn relative(path: &Path, allow_parent: bool) -> io::Result<PathBuf> {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => clean.push(name),
            Component::CurDir => {}
            Component::ParentDir if allow_parent && clean.pop() => {}
            _ => return Err(io::Error::other("path must stay inside the workspace")),
        }
    }
    Ok(clean)
}

// A descriptor stays attached to its original directory, even if another
// process renames it between opens. Never follow host symlinks.
fn open_file(root: &File, path: &Path) -> io::Result<Option<File>> {
    let mut parent = root.try_clone()?;
    let mut parts = path.components().peekable();
    while let Some(Component::Normal(name)) = parts.next() {
        let mut flags = OFlags::CLOEXEC | OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        if parts.peek().is_some() {
            flags |= OFlags::DIRECTORY;
        }
        parent = match openat(&parent, name, flags, Mode::empty()) {
            Ok(fd) => File::from(fd),
            Err(rustix::io::Errno::NOENT | rustix::io::Errno::NOTDIR) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
    }
    Ok(parent.metadata()?.is_file().then_some(parent))
}

struct Snapshot<'a> {
    root: File,
    directory: &'a Path,
    copied: HashSet<PathBuf>,
    bytes: u64,
}

impl Snapshot<'_> {
    fn copy(&mut self, path: &Path, file: File) -> io::Result<()> {
        if self.copied.contains(path) {
            return Ok(());
        }
        if self.copied.len() >= MAX_FILES {
            return Err(io::Error::other("staging exceeds 256 files"));
        }
        let destination = self.directory.join(path);
        fs::create_dir_all(destination.parent().unwrap())?;
        self.bytes += io::copy(
            &mut file.take(MAX_BYTES - self.bytes + 1),
            &mut File::create_new(destination)?,
        )?;
        if self.bytes > MAX_BYTES {
            return Err(io::Error::other("staging exceeds 16 MiB"));
        }
        self.copied.insert(path.to_owned());
        Ok(())
    }

    fn add_input(&mut self, file: &Path) -> io::Result<()> {
        let path = relative(file, false)?;
        let data = open_file(&self.root, &path)?
            .ok_or_else(|| io::Error::other("expected a regular workspace file"))?;
        self.copy(&path, data)
    }

    fn resolve(&self, importer: &Path, spec: &str) -> io::Result<(PathBuf, Option<File>)> {
        let mut found = None;
        for candidate in fino::module_candidates(importer, spec).map_err(io::Error::other)? {
            let path = relative(&candidate, true)?;
            // Reuse the snapshot, even if the original was replaced after staging.
            let file = if self.copied.contains(&path) {
                None
            } else if let Some(file) = open_file(&self.root, &path)? {
                Some(file)
            } else {
                continue;
            };
            if found.is_some() {
                return Err(io::Error::other(format!(
                    "ambiguous module {spec:?}; use an explicit extension"
                )));
            }
            found = Some((path, file));
        }
        found.ok_or_else(|| io::Error::other(format!("module {spec:?} not found")))
    }
}

fn imports(path: &Path, source: &str) -> io::Result<Vec<String>> {
    if source.len() > MAX_SOURCE {
        return Err(io::Error::other("module source exceeds 1 MiB"));
    }
    fino::staging_imports(path, source)
        .map_err(|e| io::Error::other(format!("{}: {e}", path.display())))
}

pub(super) fn prepare(directory: &Path, workspace: &Path, job: &Run) -> io::Result<()> {
    let root = open(
        workspace,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let mut snapshot = Snapshot {
        root: File::from(root),
        directory,
        copied: HashSet::new(),
        bytes: 0,
    };
    if job.files.len() > MAX_FILES {
        return Err(io::Error::other("staging exceeds 256 files"));
    }
    for file in &job.files {
        snapshot
            .add_input(file)
            .map_err(|e| io::Error::other(format!("staging {}: {e}", file.display())))?;
    }

    let entry = Path::new(match (job.language, &job.invoke) {
        (Language::Luau, _) => "<run>.luau",
        (Language::Fino, Some(_)) => "<run>.clj",
        (Language::Fino, None) => "<run>.fino",
    });
    let mut pending = vec![(entry.to_owned(), imports(entry, &job.source)?)];
    let mut scanned = HashSet::new();
    while let Some((importer, specs)) = pending.pop() {
        // Identical imports from different sites in a module resolve once.
        for spec in specs.into_iter().collect::<std::collections::BTreeSet<_>>() {
            let (path, file) = snapshot.resolve(&importer, &spec).map_err(|e| {
                io::Error::other(format!("staging {} -> {spec:?}: {e}", importer.display()))
            })?;
            if !scanned.insert(path.clone()) {
                continue;
            }
            if let Some(file) = file {
                snapshot.copy(&path, file)?;
            }
            let staged = directory.join(&path);
            if staged.metadata()?.len() > MAX_SOURCE as u64 {
                return Err(io::Error::other(format!(
                    "{}: module source exceeds 1 MiB",
                    path.display()
                )));
            }
            let source = fs::read_to_string(staged)?;
            let children = imports(&path, &source)?;
            pending.push((path, children));
        }
    }
    Ok(())
}
