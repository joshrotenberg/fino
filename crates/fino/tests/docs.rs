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
    time::{Duration, Instant},
};

#[path = "docs/embedding.rs"]
mod embedding;
#[path = "docs/markdown.rs"]
mod markdown;
#[path = "docs/processes.rs"]
mod processes;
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
    let cargo = session::real_cargo(&root, env::var_os("CARGO")).unwrap_or_else(|e| panic!("{e}"));
    let queue = Mutex::new(pages.iter());
    let results = Mutex::new(BTreeMap::new());
    thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| {
                loop {
                    let next = queue.lock().unwrap().next();
                    let Some(page) = next else { break };
                    let outcomes = session::run(&root, Path::new(FINO), &cargo, page);
                    results.lock().unwrap().insert(&page.name, outcomes);
                }
            });
        }
    });

    let (mut ran, mut checked, mut skipped) = (0, 0, Vec::new());
    let mut unseen = Vec::new();
    let mut failures = Vec::new();
    for (page, outcomes) in results.into_inner().unwrap() {
        for (block, outcome) in outcomes {
            let place = format!("{page}:{}", block.line);
            match outcome {
                Outcome::Ran => ran += 1,
                Outcome::RanUnseen => {
                    ran += 1;
                    unseen.push(place);
                }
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
    println!("{} print output that the page does not show", unseen.len());
    for place in &unseen {
        println!("not shown {place}");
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

/// The samples have a stand-in for Cargo on `PATH`. It must never be taken for
/// the real one, because it would call itself without end.
#[test]
fn the_cargo_stand_in_never_runs_itself() {
    let root = root();
    let stub = root.join("crates/fino/tests/docs/cargo.luau");
    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("cargo");
    std::os::unix::fs::symlink(&stub, &link).unwrap();
    let refused = |value: Option<&Path>| {
        session::real_cargo(&root, value.map(|path| path.as_os_str().to_owned())).unwrap_err()
    };
    assert!(refused(None).contains("not set"));
    assert!(refused(Some(Path::new("cargo"))).contains("not an absolute path"));
    assert!(refused(Some(&dir.path().join("missing"))).contains("No such file"));
    assert!(refused(Some(dir.path())).contains("not Cargo"));
    assert!(refused(Some(&stub)).contains("not Cargo"));
    assert!(refused(Some(&link)).contains("not Cargo"));
    let real = env::var_os("CARGO").expect("run this test with `cargo test`");
    assert_eq!(
        session::real_cargo(&root, Some(real.clone())).unwrap(),
        real
    );

    // The stand-in also stops by itself when it is started from a stand-in.
    std::os::unix::fs::symlink(FINO, dir.path().join("fino")).unwrap();
    let path = env::var("PATH").unwrap();
    let output = Command::new(FINO)
        .arg(&stub)
        .args(["run", "--example", "embed"])
        .env("PATH", format!("{}:{path}", dir.path().display()))
        .env("FINO_DOCS_ROOT", &root)
        .env("FINO_DOCS_CARGO", &link)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr
            .matches("the stand-in for Cargo started itself")
            .count(),
        1,
        "{stderr}"
    );
}

/// Runs the samples of a page that is only text, and returns the failures.
fn failures(text: &str) -> Vec<String> {
    let root = root();
    let cargo = session::real_cargo(&root, env::var_os("CARGO")).unwrap();
    let page = Page::parse("page.md", text).unwrap();
    session::run(&root, Path::new(FINO), &cargo, &page)
        .into_iter()
        .filter_map(|(block, outcome)| match outcome {
            Outcome::Failed(message) => Some(format!("{}: {message}", block.line)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_page_fails_when_a_sample_is_wrong() {
    let one = |text: &str, expected: &str| {
        let found = failures(text);
        let first = found.first().map_or("", String::as_str);
        assert!(first.contains(expected), "{expected}: {found:?}");
    };
    assert_eq!(failures("```sh\necho ok\n```\n"), [""; 0]);
    one("```sh\nfalse | cat\n```\n", "exit status: 1");
    one("```sh\nfalse\ntrue\n```\n", "exit status: 1");
    let shown = "\n<!-- sample: stderr -->\n\n```text\nno\n```\n";
    let fails = "<!-- sample: fails=1 -->\n\n```sh\n";
    one(&format!("{fails}false\n```\n"), "needs a stderr");
    one(&format!("{fails}true\nfalse\n```\n{shown}"), "split it");
    assert_eq!(
        failures(&format!("{fails}(echo no >&2; false)\n```\n{shown}")),
        [""; 0]
    );
    one(
        &format!("{fails}(echo other >&2; false)\n```\n{shown}"),
        "but the output is",
    );
    for hidden in [
        "~~~sh\nfalse\n~~~\n",
        "> ```sh\n> false\n> ```\n",
        "- ```sh\n  false\n  ```\n",
        "1. ~~~\n",
        "<pre>false</pre>\n",
    ] {
        assert!(Page::parse("page.md", hidden).is_err(), "{hidden}");
    }
}

/// The stand-in accepts what Cargo would, and no other names.
#[test]
fn the_cargo_stand_in_checks_its_arguments() {
    let page = |command: &str| format!("<!-- sample: checkout -->\n\n```sh\n{command}\n```\n");
    for good in [
        "cargo +1.100.1 build --release --locked -p fino --bin fino --features mcp,sqlite",
        "cargo run --quiet --locked -- -e 'return 1'",
        "cargo test --locked -p fino --test docs",
        "cargo clippy --locked --all-targets -- -D warnings",
    ] {
        assert_eq!(failures(&page(good)), [""; 0], "{good}");
    }
    for (bad, message) in [
        ("cargo test --lockd", "unknown argument --lockd"),
        ("cargo test -p finoo", "no package finoo"),
        ("cargo build --features nope", "no feature nope"),
        ("cargo run --bin nope", "no binary nope"),
        ("cargo test --test nope", "no test nope"),
        ("cargo run --example nope", "no example nope"),
        ("cargo build --profile nope", "no profile nope"),
        ("cargo publish", "unknown command publish"),
        ("cargo test extra", "unknown argument extra"),
        ("cargo test --test", "--test needs a value"),
    ] {
        let found = failures(&page(bad));
        assert!(
            found.len() == 1 && found[0].contains(message),
            "{bad}: {found:?}"
        );
    }
}

/// A page file that starts a child through Fino, which gives the child a
/// process group of its own. The child waits until it is ended.
fn hold(mark: &str) -> String {
    format!(
        "<!-- sample: file=hold.luau -->\n\n```luau\n-- fino: script\n\
         local ctx = require(\"@fino/host\").arguments(...)\n\
         print(\"ready\")\n\
         require(\"@fino/process\").run(ctx, {{\"sleep\", \"{mark}\"}})\n```\n"
    )
}

#[test]
fn no_sample_outlives_its_page() {
    let mark = format!("9{}", std::process::id());
    let hold = hold(&mark);
    let background = "<!-- sample: background wait=\"ready\" -->\n\n```sh\n";
    assert_eq!(
        failures(&format!("{hold}\n{background}fino hold.luau\n```\n")),
        [""; 0]
    );
    // The shell stops itself, so it never sees Ctrl-C.
    let stopped = background.replace("ready", "stopped");
    let stalled = failures(&format!(
        "{hold}\n{stopped}fino hold.luau &\n(sleep 1; echo stopped) &\nkill -STOP $$\n```\n"
    ));
    assert_eq!(stalled.len(), 1, "{stalled:?}");
    assert!(
        stalled[0].contains("Ctrl-C left this running"),
        "{stalled:?}"
    );
    let left = failures(&format!("```sh\nsleep {mark} &\n```\n"));
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        left[0].contains("the block left this running: sleep"),
        "{left:?}"
    );
    assert_eq!(processes::running(&mark), [""; 0]);
}

const HOLD: &str = "FINO_DOCS_HOLD";

/// The test that `no_sample_outlives_an_interrupted_test` interrupts. It does
/// nothing in a normal test run.
#[test]
fn a_sample_that_waits() {
    if let Ok(mark) = env::var(HOLD) {
        failures(&format!("{}\n```sh\nfino hold.luau\n```\n", hold(&mark)));
    }
}

/// The watchdog ends the samples when the test itself is interrupted or killed.
#[test]
fn no_sample_outlives_an_interrupted_test() {
    use rustix::process::{Pid, Signal, kill_process};
    for (index, signal) in [Signal::INT, Signal::KILL].into_iter().enumerate() {
        // Once when the shell of the sample appears, once with all of it running.
        for command in ["fino hold.luau", "sleep"] {
            let mark = format!("8{index}{}", std::process::id());
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().to_str().unwrap();
            let left = || [processes::running(path), processes::running(&mark)].concat();
            let mut child = Command::new(env::current_exe().unwrap())
                .args(["--exact", "a_sample_that_waits"])
                .env(HOLD, &mark)
                .env("TMPDIR", path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let wait = |done: &dyn Fn() -> bool| {
                let start = Instant::now();
                while !done() {
                    assert!(start.elapsed() < Duration::from_secs(60), "{:?}", left());
                    thread::sleep(Duration::from_millis(20));
                }
            };
            wait(&|| left().iter().any(|line| line.contains(command)));
            kill_process(Pid::from_child(&child), signal).unwrap();
            assert!(!child.wait().unwrap().success());
            wait(&|| left().is_empty());
        }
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
