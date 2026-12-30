//! Every fenced sample in the README and the site runs or is checked.
//! `tests/docs/README.md` describes the `sample` comments. `docs_links.rs`
//! checks the links.
#![cfg(unix)]

use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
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
    names.extend(summary.links.iter().map(|link| format!("docs/{link}")));
    assert!(names.len() > 20, "docs/SUMMARY.md lists too few pages");
    names.iter().map(|name| Page::read(&root, name)).collect()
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
