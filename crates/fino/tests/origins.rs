//! `docs/origins.md` has a row for each standard module, vendored directory
//! and direct dependency, and no row for one that is gone.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const PAGE: &str = "docs/origins.md";
const OTHER_RUNTIMES: &str = "### Names from other runtimes";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The names in backticks that start the rows under `heading`, down to the
/// next heading. Each row has to end with a plan.
fn rows(page: &str, heading: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let section = page
        .lines()
        .skip_while(|line| *line != heading)
        .skip(1)
        .take_while(|line| !line.starts_with('#'));
    for line in section.filter(|line| line.starts_with("| `") || line.starts_with("| [`")) {
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        let plan = cells[cells.len() - 1];
        assert!(
            ["Stays", "Moves", "Name stays"]
                .iter()
                .any(|start| plan.starts_with(start)),
            "{PAGE}: this row has no plan: {line}"
        );
        for name in cells[0].split('`').skip(1).step_by(2) {
            assert!(names.insert(name.to_owned()), "{PAGE}: two rows for {name}");
        }
    }
    assert!(!names.is_empty(), "{PAGE}: no rows under {heading:?}");
    names
}

#[track_caller]
fn assert_listed(what: &str, listed: &BTreeSet<String>, shipped: &BTreeSet<String>) {
    let missing: Vec<_> = shipped.difference(listed).collect();
    let gone: Vec<_> = listed.difference(shipped).collect();
    assert!(
        missing.is_empty() && gone.is_empty(),
        "{PAGE}: {what} without a row: {missing:?}. Rows for {what} that do not exist: {gone:?}"
    );
}

/// The names that `Module::named` in the registry accepts.
fn standard_modules() -> BTreeSet<String> {
    let names: BTreeSet<String> = read("crates/fino/src/stdlib.rs")
        .lines()
        .filter_map(|line| line.trim().split_once(" => Some(Self::"))
        .filter_map(|(name, _)| name.strip_prefix('"')?.strip_suffix('"'))
        .map(str::to_owned)
        .collect();
    let files = fs::read_dir(root().join("crates/fino/stdlib")).unwrap();
    assert_eq!(names.len(), files.count(), "names in src/stdlib.rs");
    names
}

/// The dependencies in a manifest that are not only for tests.
fn dependencies(manifest: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut inside = false;
    for line in read(manifest).lines().map(str::trim) {
        if let Some(table) = line.strip_prefix('[') {
            let table = table.split(']').next().unwrap_or(table);
            let shipped = !table.contains("dev-dependencies");
            inside = shipped && table.ends_with("dependencies");
            // `[dependencies.NAME]` gives one dependency a table of its own.
            if shipped && let Some((_, name)) = table.split_once("dependencies.") {
                names.insert(name.to_owned());
            }
        } else if inside
            && !line.starts_with('#')
            && let Some((name, _)) = line.split_once('=')
        {
            names.insert(name.trim().to_owned());
        }
    }
    names
}

#[test]
fn every_standard_module_has_a_row() {
    let page = read(PAGE);
    let scripts = rows(&page, "### For scripts");
    let behind = rows(&page, "### Behind other modules");
    let twice: Vec<_> = scripts.intersection(&behind).collect();
    assert!(twice.is_empty(), "{PAGE}: two rows for {twice:?}");
    let own = &scripts | &behind;
    let others = rows(&page, OTHER_RUNTIMES);
    assert_listed("standard modules", &(&own | &others), &standard_modules());
    for name in &own {
        assert!(
            name.starts_with("@fino/"),
            "{PAGE}: {name} belongs under {OTHER_RUNTIMES:?}"
        );
    }
    for name in &others {
        assert!(!name.starts_with("@fino/"), "{PAGE}: {name} is Fino's own");
    }
}

#[test]
fn every_vendored_directory_has_a_row() {
    let vendored = fs::read_dir(root().join("vendor"))
        .unwrap()
        .map(Result::unwrap)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| format!("vendor/{}", entry.file_name().display()))
        .collect();
    let listed = rows(&read(PAGE), "## Vendored code");
    assert_listed("vendored directories", &listed, &vendored);
}

#[test]
fn every_direct_dependency_has_a_row() {
    let direct =
        &dependencies("crates/fino/Cargo.toml") | &dependencies("crates/fino-convert/Cargo.toml");
    assert!(direct.contains("mlua") && direct.contains("cc") && direct.contains("libsui"));
    let listed = rows(&read(PAGE), "## Rust crates");
    assert_listed("direct dependencies", &listed, &direct);
}
