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
