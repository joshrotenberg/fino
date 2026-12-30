//! The README and the site: links resolve, and every fenced sample runs or is
//! checked. `tests/docs/README.md` describes the `sample` comments.
#![cfg(unix)]

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::Write,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    thread,
};

#[path = "docs/embedding.rs"]
mod embedding;
#[path = "docs/markdown.rs"]
mod markdown;
#[path = "docs/session.rs"]
mod session;

use markdown::{Block, Page};
use session::Outcome;

const FINO: &str = env!("CARGO_BIN_EXE_fino");

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// The README and the pages listed in `docs/SUMMARY.md`.
fn pages() -> Vec<Page> {
    let root = root();
    let summary = Page::read(&root, "docs/SUMMARY.md");
    let mut names = vec!["README.md".to_owned()];
    names.extend(summary.links.iter().map(|link| {
        assert!(
            link.target.ends_with(".md"),
            "docs/SUMMARY.md:{}: {} is not a page",
            link.line,
            link.target
        );
        format!("docs/{}", link.target)
    }));
    assert!(names.len() > 20, "docs/SUMMARY.md lists too few pages");
    names.iter().map(|name| Page::read(&root, name)).collect()
}

/// `a/b/../c` as `a/c`, or `None` when the path leaves the repository.
fn normalize(path: &Path) -> Option<PathBuf> {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(name) => result.push(name),
            Component::ParentDir => {
                if !result.pop() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(result)
}

const GITHUB: &str = "https://github.com/joshrotenberg/fino/";

fn link_problem(root: &Path, page: &Page, target: &str) -> Option<String> {
    let (path, fragment) = target
        .split_once('#')
        .map_or((target, None), |(path, fragment)| (path, Some(fragment)));
    let file = if let Some(rest) = path.strip_prefix(GITHUB) {
        let file = ["blob/main/", "tree/main/", "raw/main/"]
            .iter()
            .find_map(|prefix| rest.strip_prefix(prefix))?;
        PathBuf::from(file)
    } else if path.contains("://") || path.starts_with("mailto:") {
        return None;
    } else if path.is_empty() {
        PathBuf::from(&page.name)
    } else {
        let base = Path::new(&page.name).parent().unwrap();
        match normalize(&base.join(path)) {
            Some(file) => file,
            None => return Some("leaves the repository".to_owned()),
        }
    };
    if !root.join(&file).exists() {
        return Some("does not exist".to_owned());
    }
    let fragment = fragment?;
    if file.extension().is_none_or(|extension| extension != "md") {
        return None;
    }
    let target = Page::read(root, file.to_str().unwrap());
    (!target.anchors.contains(fragment)).then(|| format!("has no heading #{fragment}"))
}

#[test]
fn links_in_the_readme_and_the_site_resolve() {
    let root = root();
    let mut problems = Vec::new();
    let mut count = 0;
    let mut all = pages();
    all.push(Page::read(&root, "docs/SUMMARY.md"));
    for page in &all {
        for link in &page.links {
            count += 1;
            if let Some(problem) = link_problem(&root, page, &link.target) {
                problems.push(format!(
                    "{}:{}: {} {problem}",
                    page.name, link.line, link.target
                ));
            }
        }
    }
    println!("{count} links in {} files", all.len());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_guide_is_in_the_summary() {
    let listed: BTreeSet<String> = pages().into_iter().map(|page| page.name).collect();
    for entry in fs::read_dir(root().join("docs/guide")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(
            listed.contains(&format!("docs/guide/{name}")),
            "docs/SUMMARY.md does not list guide/{name}"
        );
    }
}

#[test]
fn the_readme_stays_a_front_page() {
    let size = fs::metadata(root().join("README.md")).unwrap().len();
    assert!(size < 8 * 1024, "README.md has {size} bytes");
}

/// Set `FINO_DOCS_PAGE=guide/files` to run the samples of matching pages.
#[test]
fn every_sample_runs_or_is_checked() {
    let only = env::var("FINO_DOCS_PAGE").ok();
    let pages: Vec<Page> = pages()
        .into_iter()
        .filter(|page| only.as_ref().is_none_or(|only| page.name.contains(only)))
        .collect();
    assert!(!pages.is_empty(), "no page matches {only:?}");
    let root = root();
    let queue = Mutex::new(pages.iter());
    let results = Mutex::new(BTreeMap::new());
    thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| {
                loop {
                    let next = queue.lock().unwrap().next();
                    let Some(page) = next else { break };
                    let outcomes = session::run(&root, Path::new(FINO), page);
                    results.lock().unwrap().insert(&page.name, outcomes);
                }
            });
        }
    });

    let (mut ran, mut checked, mut skipped) = (0, 0, Vec::new());
    let mut failures = Vec::new();
    for (page, outcomes) in results.into_inner().unwrap() {
        for (block, outcome) in outcomes {
            let place = format!("{page}:{}", block.line);
            match outcome {
                Outcome::Ran => ran += 1,
                Outcome::Checked => checked += 1,
                Outcome::Skipped(reason) => skipped.push(format!("{place}: {reason}")),
                Outcome::Failed(message) => failures.push(format!("{place}: {message}")),
            }
        }
    }
    let total = ran + checked + skipped.len() + failures.len();
    println!(
        "{total} blocks: {ran} ran, {checked} checked, {} skipped, {} failed",
        skipped.len(),
        failures.len()
    );
    for skip in &skipped {
        println!("skipped {skip}");
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
    if only.is_none() {
        assert!(
            skipped.len() * 10 < total,
            "{} of {total} blocks are skipped, and the limit is 10%",
            skipped.len()
        );
    }
}

/// The preprocessor points links that leave the book at GitHub, inlines pages
/// from outside `docs`, and adds the generated reference when it exists.
#[test]
fn the_site_preprocessor_rewrites_the_book() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write("docs/SUMMARY.md", "# Summary\n\n- [One](guide/one.md)\n");
    write("docs/plan.md", "# Plan\n");
    write(
        "docs/reference/README.md",
        "# Module reference\n\n[fs](fs.md)\n",
    );
    write(
        "docs/reference/fs.md",
        "<!-- Generated -->\n\n# fs\n\n[plan](../plan.md)\n",
    );
    write(
        "examples/README.md",
        "# Examples\n\n[a](a.luau) [guide](../docs/guide/one.md)\n",
    );
    let content = "# One\n\n[plan](../plan.md#x) [self](one.md#one) [code](../../src/a.rs) \
        [web](https://example.com/a) `[no](../../b)`\n\n```text\n[no](../../c)\n```\n\n\
        {{#include ../../examples/README.md}}\n";
    let book = serde_json::json!([
        {"root": dir.path().join("site"), "config": {"book": {"src": "../docs"}}, "renderer": "html"},
        {"items": [{"Chapter": {
            "name": "One", "content": content, "number": [1], "sub_items": [],
            "path": "guide/one.md", "source_path": "guide/one.md", "parent_names": [],
        }}]},
    ]);
    fs::create_dir(dir.path().join("site")).unwrap();
    let mut child = Command::new(FINO)
        .arg(root().join("scripts/site.luau"))
        .current_dir(dir.path().join("site"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(book.to_string().as_bytes()).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let book: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let items = book["items"].as_array().unwrap();
    assert_eq!(
        items[0]["Chapter"]["content"],
        "# One\n\n[plan](https://github.com/joshrotenberg/fino/blob/main/docs/plan.md#x) \
         [self](one.md#one) [code](https://github.com/joshrotenberg/fino/blob/main/src/a.rs) \
         [web](https://example.com/a) `[no](../../b)`\n\n```text\n[no](../../c)\n```\n\n\
         # Examples\n\n[a](https://github.com/joshrotenberg/fino/blob/main/examples/a.luau) \
         [guide](one.md)\n"
    );
    assert_eq!(items[1]["PartTitle"], "Module reference");
    let index = &items[2]["Chapter"];
    assert_eq!(index["path"], "reference/index.md");
    let page = &index["sub_items"][0]["Chapter"];
    assert_eq!(page["name"], "fs");
    assert_eq!(page["path"], "reference/fs.md");
    assert!(
        page["content"]
            .as_str()
            .unwrap()
            .contains("[plan](https://github.com/joshrotenberg/fino/blob/main/docs/plan.md)")
    );
}
