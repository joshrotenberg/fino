//! The module reference: pages match the declarations, every name is
//! described, every example runs, and `fino doc` prints the result.
use std::{
    env, fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
    sync::{Mutex, OnceLock},
    thread,
};

#[path = "support/reference.rs"]
mod reference;

use reference::{Example, PENDING, REGENERATE, Reference, pages_dir, read_text, slug};

const FINO: &str = env!("CARGO_BIN_EXE_fino");

fn built() -> &'static Reference {
    static BUILT: OnceLock<Reference> = OnceLock::new();
    BUILT.get_or_init(reference::build)
}

/// Script output ends lines with CRLF on Windows when it comes from `print`.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

#[test]
fn checked_in_pages_are_current() {
    let built = built();
    let mut stale = Vec::new();
    for (file, page) in &built.pages {
        let path = pages_dir().join(file);
        if !path.exists() {
            stale.push(format!("docs/reference/{file} is missing"));
            continue;
        }
        let checked_in = read_text(&path);
        if checked_in != *page {
            let line = checked_in
                .lines()
                .zip(page.lines())
                .position(|(old, new)| old != new)
                .unwrap_or_else(|| checked_in.lines().count().min(page.lines().count()));
            stale.push(format!(
                "docs/reference/{file} differs at line {}\n  checked in: {}\n  generated:  {}",
                line + 1,
                checked_in.lines().nth(line).unwrap_or("(end)"),
                page.lines().nth(line).unwrap_or("(end)"),
            ));
        }
    }
    for entry in fs::read_dir(pages_dir()).unwrap() {
        let file = entry.unwrap().file_name().into_string().unwrap();
        if !built.pages.contains_key(&file) {
            stale.push(format!("docs/reference/{file} belongs to no module"));
        }
    }
    assert!(
        stale.is_empty(),
        "{}\n\nRegenerate the pages: {REGENERATE}",
        stale.join("\n")
    );
}

#[test]
fn every_name_is_described_unless_its_module_is_pending() {
    let built = built();
    let mut problems = built.problems.clone();
    for (module, missing) in &built.missing {
        if !PENDING.contains(&module.as_str()) {
            problems.extend(
                missing
                    .iter()
                    .map(|entry| format!("{module} has no text for {entry}")),
            );
        }
    }
    for module in PENDING {
        if !built.modules.iter().any(|known| known == module) {
            problems.push(format!("PENDING names an unknown module {module}"));
        } else if !built.missing.contains_key(*module) {
            problems.push(format!("{module} is complete, remove it from PENDING"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn types_stated_in_the_prose_pass_the_checker() {
    let dir = tempfile::tempdir().unwrap();
    for (index, stated) in built().stated.iter().enumerate() {
        let file = format!("stated-{index}.luau");
        fs::write(dir.path().join(&file), &stated.source).unwrap();
        let output = Command::new(FINO)
            .args(flags(stated.source.contains("@fino/mcp")))
            .args(["check", &file])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}\n{}",
            stated.name,
            stated.source,
            text(&output.stderr)
        );
    }
}

fn flags(mcp: bool) -> &'static [&'static str] {
    if mcp && cfg!(feature = "mcp") {
        &["--mcp"]
    } else {
        &[]
    }
}

fn applies(example: &Example) -> bool {
    let platform = example.platforms.is_empty()
        || example
            .platforms
            .iter()
            .any(|platform| platform == env::consts::OS || (platform == "unix" && cfg!(unix)));
    platform
        && example
            .features
            .iter()
            .all(|feature| match feature.as_str() {
                "mcp" => cfg!(feature = "mcp"),
                "sqlite" => cfg!(feature = "sqlite"),
                other => panic!("{}: unknown feature {other}", example.name),
            })
}

fn fino(dir: &Path, example: &Example, args: &[&str]) -> Output {
    let mcp = example.features.iter().any(|feature| feature == "mcp");
    let mut child = Command::new(FINO)
        .args(flags(mcp))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A script that never reads its input can exit before this write.
    let _ = child
        .stdin
        .take()
        .unwrap()
        .write_all(example.stdin.as_bytes());
    child.wait_with_output().unwrap()
}

fn try_example(example: &Example) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in &example.files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    fs::write(dir.path().join("example.luau"), &example.source).unwrap();
    let checked = fino(dir.path(), example, &["check", "example.luau"]);
    if !checked.status.success() {
        return Err(format!("fino check failed:\n{}", text(&checked.stderr)));
    }
    if example.not_run.is_some() {
        return Ok(());
    }
    let mut args = vec!["example.luau"];
    args.extend(example.args.iter().map(String::as_str));
    let output = fino(dir.path(), example, &args);
    let (stdout, stderr) = (text(&output.stdout), text(&output.stderr));
    if output.status.success() && stdout == example.stdout && stderr == example.stderr {
        return Ok(());
    }
    Err(format!(
        "{}\nexpected output:\n{}\nactual output:\n{stdout}\nexpected standard error:\n{}\nactual standard error:\n{stderr}",
        output.status, example.stdout, example.stderr
    ))
}

/// Set `FINO_REFERENCE_MODULE=fs` to run the examples of one module.
#[test]
fn every_example_passes_the_checker_and_prints_its_output() {
    let only = env::var("FINO_REFERENCE_MODULE").ok();
    let selected: Vec<_> = built()
        .examples
        .iter()
        .filter(|example| {
            only.as_ref()
                .is_none_or(|only| slug(&example.module) == slug(only))
        })
        .collect();
    assert!(!selected.is_empty(), "no examples for {only:?}");
    let (applicable, elsewhere): (Vec<_>, Vec<_>) =
        selected.into_iter().partition(|example| applies(example));
    let queue = Mutex::new(applicable.iter());
    let failures = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(2, |count| count.get().min(8)) {
            scope.spawn(|| {
                loop {
                    let Some(example) = queue.lock().unwrap().next() else {
                        break;
                    };
                    if let Err(error) = try_example(example) {
                        failures
                            .lock()
                            .unwrap()
                            .push(format!("{}: {error}", example.name));
                    }
                }
            });
        }
    });
    for example in &elsewhere {
        println!("needs another platform or feature: {}", example.name);
    }
    let mut not_run = 0;
    for example in &applicable {
        if let Some(reason) = &example.not_run {
            not_run += 1;
            println!("checked but not run: {}: {reason}", example.name);
        }
    }
    println!(
        "{} examples run, {not_run} only checked, {} for another platform or feature",
        applicable.len() - not_run,
        elsewhere.len()
    );
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

fn doc(args: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(FINO).arg("doc").args(args).output().unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn fino_doc_lists_and_prints_every_module() {
    let (status, list, stderr) = doc(&[]);
    assert_eq!((status, stderr.as_str()), (Some(0), ""));
    for module in &built().modules {
        let name = module.strip_prefix("@fino/").unwrap_or(module);
        assert!(list.contains(name), "{name} is not in the list:\n{list}");
        for query in [name, module.as_str()] {
            let (status, page, stderr) = doc(&[query]);
            assert_eq!((status, stderr.as_str()), (Some(0), ""), "{query}");
            let heading = format!("{name}\n{}\n", "=".repeat(name.len()));
            assert!(page.starts_with(&heading), "{query}: {page}");
            assert!(page.contains(&format!("require(\"{module}\")")), "{query}");
        }
    }
}

#[test]
fn fino_doc_prints_one_entry() {
    let (status, entry, stderr) = doc(&["fs.read"]);
    assert_eq!((status, stderr.as_str()), (Some(0), ""));
    assert!(
        entry.starts_with(
            "fs.read\n=======\n\n    fs.read(ctx: Context, path: string): string\n\nReturns the whole"
        ),
        "{entry}"
    );
    assert!(!entry.contains("fs.read_bounded\n="), "{entry}");
    assert_eq!(doc(&["@fino/fs.read"]).1, entry);

    let child = doc(&["process.Child"]).1;
    assert!(child.starts_with("type Child\n----------\n"), "{child}");
    let write = doc(&["process.Child.write"]).1;
    assert!(
        write.starts_with("- `Child.write(data: string): ()`: "),
        "{write}"
    );
    assert!(child.contains(write.lines().next().unwrap()), "{child}");
    let option = doc(&["process.RunOptions.timeout_ms"]).1;
    assert!(option.starts_with("- `timeout_ms: number?`: "), "{option}");
    assert!(option.lines().all(|line| line.len() <= 80), "{option}");
}

#[test]
fn fino_doc_suggests_a_name_and_rejects_other_arguments() {
    let list = "Run `fino doc` to list the modules.";
    let process = "Run `fino doc process` to see its names.";
    for (query, closest, hint) in [
        ("fs.raed", "fs.read", "Run `fino doc fs` to see its names."),
        ("proces", "process", list),
        ("process.spwan", "process.spawn", process),
        ("spawn_shell", "process.spawn_shell", list),
        ("process.child", "process.Child", process),
    ] {
        let (status, stdout, stderr) = doc(&[query]);
        assert_eq!((status, stdout.as_str()), (Some(1), ""), "{query}");
        assert_eq!(
            stderr,
            format!("no documentation for {query:?}, closest: {closest}\n{hint}\n")
        );
    }
    let (status, _, stderr) = doc(&["qqqqqqqqqqqq"]);
    assert_eq!(status, Some(1));
    assert_eq!(
        stderr,
        format!("no documentation for \"qqqqqqqqqqqq\"\n{list}\n")
    );
    let (status, usage, _) = doc(&["--help"]);
    assert_eq!(status, Some(0));
    for args in [&["fs", "json"][..], &["--json"]] {
        let (status, stdout, stderr) = doc(args);
        assert_eq!((status, stdout.as_str()), (Some(1), ""), "{args:?}");
        assert_eq!(stderr, usage, "{args:?}");
    }
}
