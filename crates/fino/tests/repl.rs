use std::{
    fs,
    io::Write,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

// Always reap the session, including after a failed assertion or a timeout.
struct Session(Child);

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_until(dir: &Path, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "timed out\nstdout:\n{}\nstderr:\n{}",
            fs::read_to_string(dir.join("stdout")).unwrap(),
            fs::read_to_string(dir.join("stderr")).unwrap(),
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn reloads_refresh_from_disk_on_the_row_returned_by_main() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/line-total");
    for entry in fs::read_dir(example).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let path = dir.join("main.clj");
    let source = fs::read_to_string(&path).unwrap().replace(
        "(let [rows",
        "(print \"initializing-line-total\")\n(let [rows",
    );
    fs::write(&path, &source).unwrap();

    let mut repl = Session(
        Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(dir)
            .args(["-i", "main.clj", "coffee"])
            .stdin(Stdio::piped())
            .stdout(fs::File::create(dir.join("stdout")).unwrap())
            .stderr(fs::File::create(dir.join("stderr")).unwrap())
            .spawn()
            .unwrap(),
    );
    let mut input = repl.0.stdin.take().unwrap();
    let stdout = || fs::read_to_string(dir.join("stdout")).unwrap();
    writeln!(
        input,
        r#"(def original-row workspace)
(def old-refresh refresh)
(set! workspace.quantity 6)
(string.format "edited:%s:%s:%.2f" workspace.label (tostring (rawequal original-row (refresh workspace))) workspace.total)"#
    )
    .unwrap();
    wait_until(dir, || stdout().contains("edited:coffee:true:27.00"));

    // Change the real file only once the running VM has acknowledged the edit.
    fs::write(
        &path,
        source.replace("rows.discount 10", "rows.discount 20"),
    )
    .unwrap();
    writeln!(
        input,
        r#"(reload refresh)
(def last-good refresh)
(string.format "old:%s:%.2f" (tostring (rawequal original-row (old-refresh workspace))) workspace.total)
(string.format "new:%s:%.2f" (tostring (rawequal original-row (refresh workspace))) workspace.total)"#
    )
    .unwrap();
    wait_until(dir, || stdout().contains("new:true:24.00"));

    fs::write(&path, "(").unwrap();
    writeln!(
        input,
        r#"(reload refresh)
(h old-refresh)
(s old-refresh)
(h refresh)
(s module.refresh)
(s print)
(string.format "after-error:%s:%s:%.2f" (tostring (rawequal refresh last-good)) (tostring (rawequal original-row (module.refresh workspace))) workspace.total)"#
    )
    .unwrap();
    wait_until(dir, || stdout().contains("after-error:true:true:24.00"));

    fs::write(
        &path,
        source.replace("rows.discount 10", "rows.discount 30"),
    )
    .unwrap();
    writeln!(
        input,
        r#"(reload refresh)
(string.format "repaired:%s:%d:%.2f" (tostring (rawequal original-row (refresh workspace))) workspace.quantity workspace.total)"#
    )
    .unwrap();
    drop(input);
    wait_until(dir, || repl.0.try_wait().unwrap().is_some());
    let stderr = fs::read_to_string(dir.join("stderr")).unwrap();
    assert!(repl.0.wait().unwrap().success(), "{stderr}");
    assert!(stderr.contains("main.clj"), "{stderr}");
    assert!(stderr.contains("no Fino source"), "{stderr}");
    let output = stdout();
    // At lookup time the file contains only "(". Both versions come from the
    // snapshots attached to the two live functions, including the source macro.
    let location = format!("{}:6:15", path.canonicalize().unwrap().display());
    for (name, discount) in [("old-refresh", 10), ("refresh", 20)] {
        let expected = format!(
            "{name} [^rows.Row row]\n{location}\n{location}\n(fn [^rows.Row row]\n                (->> row (rows.discount {discount})))\n"
        );
        assert!(output.contains(&expected), "missing {expected:?}\n{output}");
    }
    for expected in ["coffee 18.00", "old:true:27.00", "repaired:true:6:21.00"] {
        assert!(output.contains(expected), "{expected:?} missing\n{output}");
    }
    assert_eq!(output.matches("reloaded refresh").count(), 2, "{output}");
    assert_eq!(
        output.matches("initializing-line-total").count(),
        1,
        "{output}"
    );
    assert_eq!(
        output.lines().filter(|l| l.starts_with("coffee ")).count(),
        1,
        "{output}"
    );
}

#[test]
fn reloads_workspace_describe_and_its_helper_on_the_edited_report() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/file-summary");
    for filename in ["main.clj", "types.luau"] {
        fs::copy(example.join(filename), dir.join(filename)).unwrap();
    }
    let data = dir.join("data");
    fs::create_dir(&data).unwrap();
    fs::write(data.join("notes.txt"), "one two\n").unwrap();
    let entry = dir.join("main.clj");
    let source = fs::read_to_string(&entry).unwrap();

    let mut repl = Session(
        Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(dir)
            .args(["-i", "main.clj", "data"])
            .stdin(Stdio::piped())
            .stdout(fs::File::create(dir.join("stdout")).unwrap())
            .stderr(fs::File::create(dir.join("stderr")).unwrap())
            .spawn()
            .unwrap(),
    );
    let mut input = repl.0.stdin.take().unwrap();
    let stdout = || fs::read_to_string(dir.join("stdout")).unwrap();
    writeln!(
        input,
        r#"(def original-workspace workspace)
(def edited-row (get workspace.files 1))
(def saved workspace.describe)
(set! edited-row.file "edited.txt")
(set! edited-row.words 7)
(workspace.refresh)
(print (str "before=" (saved)))"#
    )
    .unwrap();
    wait_until(dir, || {
        stdout().contains("before=edited.txt: 8 bytes, 1 lines, 7 words\n")
    });

    let updated = source.replace(
        "%s: %d bytes, %d lines, %d words",
        "%s | bytes=%d lines=%d words=%d",
    );
    assert_ne!(updated, source);
    fs::write(&entry, &updated).unwrap();
    writeln!(
        input,
        r#"(reload workspace.describe)
(def last-good workspace.describe)
(print (str "saved=" (saved)))
(print (str "replacement=" (workspace.describe)))
(print (str "same-workspace=" (rawequal original-workspace workspace) " same-row=" (rawequal edited-row (get workspace.files 1))))
(s workspace.describe)"#
    )
    .unwrap();
    wait_until(dir, || {
        stdout().contains("replacement=edited.txt | bytes=8 lines=1 words=7\n")
    });

    let broken = updated.replace("(string.format \"%s |", "(missing-format \"%s |");
    let (line_no, line) = broken
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("missing-format"))
        .unwrap();
    let column = line.find("missing-format").unwrap() + 1;
    fs::write(&entry, &broken).unwrap();
    writeln!(
        input,
        r#"(reload workspace.describe)
(print (str "after-broken-helper=" (rawequal last-good workspace.describe) " " (workspace.describe)))"#
    )
    .unwrap();
    wait_until(dir, || {
        stdout().contains("after-broken-helper=true edited.txt | bytes=8 lines=1 words=7\n")
    });

    let bad_factory = updated.replace(
        "(fn [] (describe-row stats))",
        r#"(set! stats.words 100) (set! stats.describe (fn [] "corrupted")) (fn [] "replacement")"#,
    );
    assert_ne!(bad_factory, updated);
    fs::write(&entry, bad_factory).unwrap();
    writeln!(
        input,
        r#"(reload workspace.describe)
(print (str "after-bad-factory=" (rawequal last-good workspace.describe) " " (workspace.describe)))"#
    )
    .unwrap();
    wait_until(dir, || {
        stdout().contains("after-bad-factory=true edited.txt | bytes=8 lines=1 words=7\n")
    });

    fs::write(&entry, updated).unwrap();
    writeln!(
        input,
        r#"(def unrelated (fn [] "unrelated"))
(set! workspace {{:describe unrelated}})
(reload workspace.describe)
(print (str "unrelated-unchanged=" (rawequal unrelated workspace.describe)))
(set! workspace original-workspace)
(print (str "original-unchanged=" (rawequal last-good workspace.describe) " " (workspace.describe)))"#
    )
    .unwrap();
    drop(input);
    wait_until(dir, || repl.0.try_wait().unwrap().is_some());

    let errors = fs::read_to_string(dir.join("stderr")).unwrap();
    assert!(repl.0.wait().unwrap().success(), "{errors}");
    let location = format!(
        "{}:{}:{column}: unbound symbol 'missing-format'",
        entry.canonicalize().unwrap().display(),
        line_no + 1
    );
    assert!(errors.contains(&location), "{errors}");
    assert!(
        errors.contains("workspace method factory must directly return a function literal"),
        "{errors}"
    );
    assert!(
        errors.contains("method reload requires the workspace returned by the entry function"),
        "{errors}"
    );
    let output = stdout();
    for expected in [
        "saved=edited.txt: 8 bytes, 1 lines, 7 words\n",
        "same-workspace=true same-row=true\n",
        "(fn [] (describe-row stats))",
        "unrelated-unchanged=true\n",
        "original-unchanged=true edited.txt | bytes=8 lines=1 words=7\n",
    ] {
        assert!(output.contains(expected), "missing {expected:?}\n{output}");
    }
    assert_eq!(
        output.matches("reloaded workspace.describe").count(),
        1,
        "{output}"
    );
}
