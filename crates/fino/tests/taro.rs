//! Taro files run, check, test, build and debug like Luau files, and every
//! message about one names the Taro file.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use sha2::{Digest, Sha256};

struct Project(tempfile::TempDir);

impl Project {
    fn new<const N: usize>(files: [(&str, &str); N]) -> Self {
        let directory = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = directory.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Self(directory)
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(env!("CARGO_BIN_EXE_fino"), args)
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>, args: &[&str]) -> Output {
        Command::new(program)
            .current_dir(self.0.path())
            .args(args)
            .output()
            .unwrap()
    }

    /// The standard output of a run that has to pass.
    #[track_caller]
    fn output(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(output.status.success(), "{output:?}");
        text(&output.stdout)
    }

    /// The standard error of a run that has to fail with status 1.
    #[track_caller]
    fn failure(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        text(&output.stderr)
    }

    /// Path of a file as messages show it.
    fn path(&self, name: &str) -> String {
        let directory = self.0.path().canonicalize().unwrap();
        directory.join(name).display().to_string()
    }
}

/// Output of `fino build` that the system can start.
const APP: &str = if cfg!(windows) { "app.exe" } else { "app" };

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec())
        .unwrap()
        .replace("\r\n", "\n")
}

fn vendored() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/taro")
}

#[test]
fn vendored_files_are_those_of_the_release() {
    let release = fs::read(vendored().join("release.json")).unwrap();
    let release: serde_json::Value = serde_json::from_slice(&release).unwrap();
    let files = release["files"].as_object().unwrap();
    for (name, hash) in files {
        let contents = fs::read(vendored().join(name)).unwrap();
        let actual = format!("{:x}", Sha256::digest(contents));
        assert_eq!(
            Some(actual.as_str()),
            hash.as_str(),
            "{name} differs from the release"
        );
    }
    let mut found = vec!["LICENSE".to_owned()];
    for directory in ["lib", "src"] {
        for entry in fs::read_dir(vendored().join(directory)).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            found.push(format!("{directory}/{name}"));
        }
    }
    found.sort();
    let mut listed: Vec<_> = files.keys().cloned().collect();
    listed.sort();
    assert_eq!(found, listed);
}

#[test]
fn a_file_gets_the_context_and_finds_fino_modules_by_name() {
    let project = Project::new([
        (
            "main.taro",
            r#"(local (ctx argv) ...)
(print (json.encode {:args argv :text (fs.read ctx "data/a.txt")}))
(print (hash.sha256 ""))
; A name of the file's own hides the module.
(local path "mine")
(print path)
"#,
        ),
        ("data/a.txt", "hello"),
    ]);
    assert_eq!(
        project.output(&["main.taro", "x", "y"]),
        "{\"args\":[\"x\",\"y\"],\"text\":\"hello\"}\n\
         e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\nmine\n"
    );
    assert_eq!(project.output(&["check", "main.taro"]).trim(), "");
}

#[test]
fn every_documented_module_is_a_plain_name() {
    let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("reference");
    let mut names: Vec<String> = fs::read_dir(reference)
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".md").map(str::to_owned)
        })
        .filter(|name| name.chars().all(|c| c.is_ascii_alphanumeric()))
        .filter(|name| !["README", "index"].contains(&name.as_str()))
        .collect();
    names.sort();
    assert!(names.contains(&"fs".to_owned()), "{names:?}");
    if !cfg!(feature = "mcp") {
        names.retain(|name| name != "mcp");
    }
    if !cfg!(feature = "sqlite") {
        names.retain(|name| name != "sqlite");
    }
    let uses: String = names
        .iter()
        .map(|name| format!("(assert (= \"table\" (type {name})) \"{name}\")\n"))
        .collect();
    let project = Project::new([("main.taro", &uses)]);
    let args = ["--mcp", "main.taro"];
    project.output(&args[usize::from(!cfg!(feature = "mcp"))..]);
}

#[test]
fn taro_and_luau_modules_require_each_other() {
    let project = Project::new([
        (
            "main.taro",
            "(local shapes (require :./shapes))\n(local tax (require :./tax))\n\
             (import-macros {: twice} :./macros)\n\
             (print (tax.add (shapes.area {:w 2 :h 5})) (twice 4))\n",
        ),
        (
            "shapes.taro",
            "(export-type Shape {:w number :h number})\n\
             (fn area [{: w : h}: Shape] -> number (* w h))\n{: area}\n",
        ),
        (
            "tax.luau",
            "--!strict\nlocal core = require(\"@taro/core\")\nlocal shapes = require(\"./shapes\")\n\
             local one: shapes.Shape = {w = 1, h = 1}\n\
             return {add = function(n: number): number\n    return core.sum({n, shapes.area(one)})\nend}\n",
        ),
        ("macros.taro", "(macro twice [x] `(* 2 ,x))\n"),
    ]);
    assert_eq!(project.output(&["main.taro"]), "11\t8\n");
    assert_eq!(project.output(&["check", "main.taro"]), "");
    assert_eq!(project.output(&["check", "tax.luau"]), "");
}

const FAILING: &str = r#"#!/usr/bin/env fino
(fn price [item: any] -> number
  (+ (tonumber item.extra)
     (tonumber item.cost.amount)))

(fn report [items: [any]]
  (each [_ item (ipairs items)]
    (print
      item.name
      (price item))))

(print (pcall price {:extra 1}))
(print (select 2 (xpcall price debug.traceback {:extra 1})))
(report [{:name "tea" :extra 3 :cost {:amount 3}}
         {:name "milk" :extra 1}])
"#;

#[test]
fn run_time_errors_name_lines_of_the_taro_file() {
    let project = Project::new([("main.taro", FAILING)]);
    let output = project.run(&["main.taro"]);
    let path = project.path("main.taro");
    let stdout = text(&output.stdout);
    assert!(
        stdout.contains(&format!("false\t{path}:4: attempt to index nil")),
        "{stdout}"
    );
    assert!(
        stdout.contains(&format!("{path}:4 function price\n")),
        "{stdout}"
    );
    assert!(stdout.contains("tea\t6\n"), "{stdout}");
    let stderr = text(&output.stderr);
    for line in [
        format!("runtime error: {path}:4: attempt to index nil with 'amount'\n"),
        format!("{path}:4: in function 'price'\n"),
        format!("{path}:10: in function 'report'\n"),
        format!("{path}:14: in function"),
    ] {
        assert!(stderr.contains(&line), "{line:?} is not in {stderr}");
    }
}

#[test]
fn compile_errors_show_the_place() {
    let project = Project::new([
        ("main.taro", "(local x 1)\n(print (+ x unknown-name))\n"),
        ("user.luau", "return require(\"./main\")\n"),
        ("open.taro", "(print \"é\" (+ 1 2)\n"),
        ("macro.taro", "(import-macros {: m} :./missing)\n"),
    ]);
    let path = project.path("main.taro");
    let place = format!(
        "{path}:2:13: unknown name unknown-name\n(print (+ x unknown-name))\n            ^"
    );
    for args in [
        &["main.taro"][..],
        &["user.luau"],
        &["build", "main.taro", "-o", APP],
    ] {
        let stderr = project.failure(args);
        assert!(stderr.contains(&place), "{args:?}: {stderr}");
    }
    let stderr = project.failure(&["check", "user.luau"]);
    assert!(stderr.contains(&place), "{stderr}");
    assert!(project.failure(&["open.taro"]).contains("open.taro:"));
    let stderr = project.failure(&["macro.taro"]);
    assert!(
        stderr.contains("macro.taro:1:22: cannot find ")
            && !stderr.contains("runtime error: cannot"),
        "{stderr}"
    );
}

#[test]
fn the_checker_reports_taro_positions() {
    let project = Project::new([(
        "main.taro",
        "(fn twice [n: number] -> number\n  (* 2 n))\n\n(print \"ä\"\n       (twice \"3\"))\n\
         (local total 1)\n(do\n  (local total 2)\n  (print total))\n(print total)\n",
    )]);
    let stderr = project.failure(&["check", "main.taro"]);
    assert!(
        stderr
            .contains("main.taro:5:15: TypeError: Expected this to be 'number', but got 'string'"),
        "{stderr}"
    );
    assert!(
        stderr.contains("main.taro:8:")
            && stderr.contains("shadows previous declaration at line 6\n"),
        "{stderr}"
    );
    let report = project.run(&["check", "--json", "main.taro"]);
    let report: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    let diagnostics = report["diagnostics"].as_array().unwrap();
    let shadow = diagnostics.iter().find(|d| d["code"] == "LocalShadow");
    let message = shadow.unwrap()["message"].as_str().unwrap();
    assert!(message.ends_with("at line 6"), "{message}");
}

#[test]
fn the_value_of_a_script_is_not_taken_for_exports() {
    let project = Project::new([
        ("value.taro", "(print \"ran\")\n{:not \"main\"}\n"),
        ("number.taro", "(print \"ran\")\n(+ 1 2)\n"),
        (
            "values.taro",
            "(print \"ran\")\n(pcall error \"ignored\")\n",
        ),
        (
            "shebang.taro",
            "#!/usr/bin/env fino\n(print \"ran\")\n(+ 1 2)\n",
        ),
        (
            "main.taro",
            "{:main (fn [ctx: any argv: [string]] (print \"main\" (type ctx) (. argv 1)))}\n",
        ),
        (
            "tasks.taro",
            "{:tasks {:greet (fn [_: any argv: [string]] (print \"hi\" (. argv 1)))}}\n",
        ),
    ]);
    for file in ["value.taro", "number.taro", "values.taro", "shebang.taro"] {
        assert_eq!(project.output(&[file]), "ran\n", "{file}");
    }
    project.output(&["build", "values.taro", "-o", APP]);
    let built = project.command(project.0.path().join(APP), &[]);
    assert_eq!(text(&built.stdout), "ran\n", "{built:?}");
    assert_eq!(project.output(&["main.taro", "x"]), "main\ttable\tx\n");
    assert_eq!(
        project.output(&["task", "tasks.taro", "greet", "x"]),
        "hi\tx\n"
    );
}

#[test]
fn script_commands_work_through_the_context() {
    if cfg!(windows) {
        return;
    }
    let project = Project::new([(
        "main.taro",
        r#"(local ctx ...)
(local script (require :@taro/script))
(local {: sh : sh!} (script.commands ctx))
(print (sh "printf" "a b\n"))
(print (sh "cat" {:stdin "in"}))
(print (sh "/bin/sh" "-c" "printf %s \"$NAME\"; pwd" {:cwd "/" :env {:NAME "x"}}))
(sh! "echo" "shown")
(print (pcall sh "/bin/sh" "-c" "echo why >&2; exit 3"))
(print (pcall sh "sleep" "5" {:timeout 0.05}))
(print (pcall sh "no-such-program-here"))
(print (pcall sh "a" {} "b"))
(print (pcall (. (script.commands (:: nil any)) :sh) "a"))
(sh "false")
"#,
    )]);
    assert_eq!(text(&project.run(&["check", "main.taro"]).stderr), "");
    let output = project.run(&["main.taro"]);
    let stdout = text(&output.stdout);
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines[..4], ["a b", "in", "x/", "shown"], "{stdout}");
    assert!(
        lines[4].starts_with("false\t/bin/sh -c \"echo why >&2; exit 3\" exited with code 3: why"),
        "{stdout}"
    );
    assert!(lines[5].contains("timeout: exceeded 0.05 s"), "{stdout}");
    assert!(lines[6].contains("no-such-program-here"), "{stdout}");
    assert!(lines[7].ends_with("got a table"), "{stdout}");
    assert!(
        lines[8].contains("must be the script context (ctx), got nil"),
        "{stdout}"
    );
    let stderr = text(&output.stderr);
    let expected = format!(
        "{}:13: false exited with code 1\n",
        project.path("main.taro")
    );
    assert!(stderr.contains(&expected), "{stderr}");
}

#[test]
fn a_library_that_needs_lune_says_so() {
    let project = Project::new([
        ("api.taro", "(local a (require :@taro/api))\n(print a)\n"),
        ("none.taro", "(local a (require :@taro/none))\n(print a)\n"),
        (
            "host.luau",
            "_G.require = function() error(\"the host's own reason\") end\nrequire(\"@taro/none\")\n",
        ),
    ]);
    for args in [&["api.taro"][..], &["check", "api.taro"]] {
        let stderr = project.failure(args);
        assert!(
            stderr.contains("@taro/api needs Lune's libraries and does not run on fino"),
            "{stderr}"
        );
    }
    let stderr = project.failure(&["host.luau"]);
    assert!(
        stderr.contains("unknown Taro library \"@taro/none\"")
            && stderr.contains("the host's own reason"),
        "{stderr}"
    );
    let stderr = project.failure(&["none.taro"]);
    assert!(
        stderr.contains("unknown Taro library \"@taro/none\"; fino has @taro/core,"),
        "{stderr}"
    );
}

#[test]
fn macros_cannot_reach_the_script_or_change_the_compiler() {
    let project = Project::new([
        (
            "reach.taro",
            "(macro found []\n  (table.concat (icollect [_ name (ipairs [:require :ctx :getfenv :setfenv])]\n    \
             (type (. _G name))) \" \"))\n(print (found))\n",
        ),
        (
            "change.taro",
            "(macro change [] (tset string :rep nil) 1)\n(print (change))\n",
        ),
    ]);
    assert_eq!(project.output(&["reach.taro"]), "nil nil nil nil\n");
    let stderr = project.failure(&["change.taro"]);
    assert!(
        stderr.contains("attempt to modify a readonly table"),
        "{stderr}"
    );
}

#[test]
fn the_output_of_a_macro_stays_out_of_a_report() {
    let project = Project::new([(
        "main.taro",
        "(macro noisy [] (do (print \"from macro\" 1) 2))\n(print (noisy))\n",
    )]);
    let output = project.run(&["check", "--json", "main.taro"]);
    assert_eq!(
        text(&output.stdout),
        "{\"ok\":true,\"diagnostics\":[]}\n",
        "{output:?}"
    );
    assert_eq!(text(&output.stderr), "from macro\t1\n");
    assert_eq!(project.output(&["main.taro"]), "2\n");
}

#[test]
fn macro_files_can_have_a_dot_in_their_name() {
    let project = Project::new([
        (
            "main.taro",
            "(import-macros {: one} :./macros.v1)\n(print (one))\n",
        ),
        (
            "full.taro",
            "(import-macros {: one} :./macros.taro)\n(print (one))\n",
        ),
        ("macros.taro", "(macro one [] \"plain\")\n"),
        ("macros.v1.taro", "(macro one [] \"v1\")\n"),
    ]);
    assert_eq!(project.output(&["main.taro"]), "v1\n");
    assert_eq!(project.output(&["full.taro"]), "plain\n");
}

#[test]
fn a_limit_of_luau_names_the_taro_line() {
    let values: String = (0..300).map(|n| format!(" (tostring {n})")).collect();
    let source = format!("{}(print{values})\n", "; comment\n".repeat(50));
    // Luau shows only the end of a long name. Windows limits the whole path.
    let repeat = if cfg!(windows) { 1 } else { 12 };
    let directory = vec!["a-long-directory-name"; repeat].join("/");
    let long = format!("{directory}/main.taro");
    let project = Project::new([("main.taro", &source), (&long, &source)]);
    for args in [
        &["main.taro"][..],
        &[&long],
        &["build", "main.taro", "-o", APP],
    ] {
        let stderr = project.failure(args);
        assert!(
            stderr.contains("main.taro:51: Out of registers"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
#[cfg(unix)]
fn an_interrupt_ends_a_script_that_waits_in_sh() {
    use std::{os::unix::process::ExitStatusExt, process::Stdio, time::Duration};

    let project = Project::new([(
        "main.taro",
        "(local ctx ...)\n(local script (require :@taro/script))\n\
         (local {: sh!} (script.commands ctx))\n(sh! \"/bin/sh\" \"-c\" \"echo ready; sleep 20\")\n",
    )]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(project.0.path())
        .arg("main.taro")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
    std::io::BufRead::read_line(&mut stdout, &mut ready).unwrap();
    assert_eq!(ready, "ready\n");
    std::thread::sleep(Duration::from_millis(50));
    let id = child.id().to_string();
    let sent = Command::new("kill").args(["-INT", &id]).status().unwrap();
    assert!(sent.success());
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(130),
        "{:?} {output:?}",
        output.status.signal()
    );
}

#[test]
fn test_files_use_deftest_or_export_cases() {
    let project = Project::new([
        (
            "sum_test.taro",
            "(import-macros {: deftest : assert-eq} :@taro/test)\n\
             (deftest adds (assert-eq 3 (+ 1 2)))\n\
             (deftest fails\n  (assert-eq [1 2] [1 3]))\n",
        ),
        (
            "tests/files.test.taro",
            "{:reads (fn [ctx: any] (test.equal (fs.read ctx \"a.txt\") \"text\"))}\n",
        ),
        (
            "dash-test.taro",
            "(import-macros {: deftest} :@taro/test)\n(deftest passes nil)\n",
        ),
        (
            "both.test.luau",
            "require(\"./helper\")\nreturn {own = function() error(\"own fails\") end}\n",
        ),
        (
            "helper.taro",
            "(import-macros {: deftest} :@taro/test)\n(deftest helps nil)\n{:ok true}\n",
        ),
        ("written.test.taro", "{:runs (fn [] nil)}\n"),
        ("written.test.luau", "error(\"an old copy\")\n"),
        ("contest.taro", "(error \"not a test file\")\n"),
        ("a.txt", "text"),
    ]);
    let output = project.run(&["test"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = text(&output.stdout);
    for line in [
        "PASS dash-test.taro::passes\n",
        "PASS sum_test.taro::adds\n",
        "FAIL sum_test.taro::fails\n",
        "PASS tests/files.test.taro::reads\n",
        "PASS both.test.luau::helps\n",
        "FAIL both.test.luau::own\n",
        "5 passed, 2 failed, 0 suite errors\n",
    ] {
        assert!(stdout.contains(line), "{line:?} is not in {stdout}");
    }
    let place = format!(
        "{}:4: [1 3]: expected [1 2], got [1 3]\n",
        project.path("sum_test.taro")
    );
    assert!(stdout.contains(&place), "{stdout}");
    let one = project.output(&["test", "sum_test.taro", "--filter", "adds"]);
    assert!(
        one.ends_with("1 passed, 0 failed, 0 suite errors\n"),
        "{one}"
    );
}

#[test]
fn a_standalone_keeps_taro_lines_and_no_taro_source() {
    let helper = "; a comment that only the source has\n(local c (require :@taro/core))\n\
                  {:total (fn [items: [number]] -> number (c.sum items))}\n";
    let project = Project::new([
        (
            "app.taro",
            FAILING.trim_start_matches("#!/usr/bin/env fino\n"),
        ),
        (
            "ok.taro",
            "(local (ctx argv) ...)\n(local h (require :./helper))\n\
             (print (h.total [1 2 3]) (# argv) (type (. ctx :fs)))\n{:unused 1}\n",
        ),
        ("helper.taro", helper),
    ]);
    for flags in [&[][..], &["--bytecode"]] {
        for (source, name) in [("app.taro", "app"), ("ok.taro", "ok")] {
            let output = format!("{name}{}{}", flags.len(), std::env::consts::EXE_SUFFIX);
            let args = [&["build"], flags, &[source, "-o", &output]].concat();
            project.output(&args);
            let program = project.0.path().join(&output);
            let contents = fs::read(&program).unwrap();
            let comment = b"a comment that only the source has";
            assert!(!contents.windows(comment.len()).any(|part| part == comment));
            let result = project.command(&program, &["x"]);
            if name == "ok" {
                assert_eq!(text(&result.stdout), "6\t1\ttable\n", "{result:?}");
                continue;
            }
            let stderr = text(&result.stderr);
            assert!(
                stderr.contains("runtime error: app.taro:3: attempt to index nil with 'amount'\n")
                    && stderr.contains("\tapp.taro:9: in function 'report'\n"),
                "{flags:?}: {stderr}"
            );
        }
    }
}

#[test]
fn a_build_does_not_replace_a_macro_file() {
    let project = Project::new([
        (
            "main.taro",
            "(import-macros {: one} :./macros)\n(print (one))\n",
        ),
        ("macros.taro", "(macro one [] 1)\n"),
        (
            "other.taro",
            "(import-macros {: one} :./inner)\n(print (one))\n",
        ),
        ("inner/init.taro", "(macro one [] 1)\n"),
    ]);
    let output = project.run(&["build", "other.taro", "-o", "inner.taro"]);
    assert!(!output.status.success(), "{output:?}");
    let output = project.run(&["build", "main.taro", "-o", "macros.taro"]);
    assert!(!output.status.success(), "{output:?}");
    let kept = fs::read_to_string(project.0.path().join("macros.taro")).unwrap();
    assert_eq!(kept, "(macro one [] 1)\n");
}

#[test]
fn a_taro_file_comes_before_the_luau_that_taro_wrote_beside_it() {
    let project = Project::new([
        ("plain.taro", "(print (. (require :./m) :from))\n"),
        ("explicit.taro", "(print (. (require :./m.luau) :from))\n"),
        ("user.luau", "print(require(\"./m\").from)\n"),
        ("m.taro", "{:from \"taro\"}\n"),
        ("m.luau", "return {from = \"luau\"}\n"),
    ]);
    assert_eq!(project.output(&["plain.taro"]), "taro\n");
    assert_eq!(project.output(&["user.luau"]), "taro\n");
    assert_eq!(project.output(&["explicit.taro"]), "luau\n");
    project.output(&["build", "user.luau", "-o", APP]);
    let built = project.command(project.0.path().join(APP), &[]);
    assert_eq!(text(&built.stdout), "taro\n", "{built:?}");
}

#[test]
fn line_ends_and_wide_text_keep_their_places() {
    let source = "(print \"zoë 🎉\")\n(fn f [] \"two\")\n(print \"é\" (f)\n  (error \"no\"))\n";
    let wrong = source.replace("error \"no\"", "math.floor \"é\"");
    let project = Project::new([
        ("lf.taro", source),
        ("crlf.taro", &source.replace('\n', "\r\n")),
        ("wrong-lf.taro", &wrong),
        ("wrong-crlf.taro", &wrong.replace('\n', "\r\n")),
    ]);
    for name in ["lf.taro", "crlf.taro"] {
        let stderr = project.failure(&[name]);
        assert!(stderr.contains(&format!("{name}:4: ")), "{stderr}");
        let stderr = project.failure(&["check", &format!("wrong-{name}")]);
        assert!(stderr.contains(&format!("{name}:4:15: ")), "{stderr}");
    }
}

#[test]
fn a_vm_keeps_line_tables_through_collection_and_deep_functions() {
    // Many functions on lines that move back and forth, each with its own
    // table, and a collection after every load.
    let functions: String = (0..60)
        .map(|n| {
            format!("(tset fs {n} (fn [x: any]\n  (fn []\n    (let [y 1]\n      (error {n})))))\n")
        })
        .collect();
    let source = format!(
        "(local fs: {{[number] any}} {{}})\n{functions}\
         (for [n 0 59]\n  (table.create 20000 n)\n  (local (_ e) (pcall ((. fs n) 1)))\n  \
         (assert (= (tostring e) (.. \"PATH:\" (+ 5 (* n 4)) \": \" n)) (tostring e)))\n(print \"ok\")\n"
    );
    let project = Project::new([("main.taro", "")]);
    let source = source.replace("PATH", &project.path("main.taro").replace('\\', "\\\\"));
    fs::write(project.0.path().join("main.taro"), source).unwrap();
    assert_eq!(project.output(&["main.taro"]), "ok\n");
}
