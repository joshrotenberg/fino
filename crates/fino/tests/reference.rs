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

use serde_json::{Value, json};

use reference::{
    Example, PENDING, RECORDS, REGENERATE, Reference, Stated, examples_in, missing_in, pages_dir,
    read_text, slug, sources, stated_checks,
};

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
    for stated in &built().stated {
        // Without the feature, `fino check` refuses the module itself.
        if stated.source.contains("@fino/mcp") && !cfg!(feature = "mcp") {
            continue;
        }
        if let Err(error) = try_stated(stated) {
            panic!("{}\n{}\n{error}", stated.name, stated.source);
        }
    }
}

fn try_stated(stated: &Stated) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("stated.luau"), &stated.source).unwrap();
    let output = Command::new(FINO)
        .args(flags(stated.source.contains("@fino/mcp")))
        .args(["check", "stated.luau"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let stderr = text(&output.stderr);
    // A script that must fail has to fail for its types.
    let expected = if stated.accepted {
        output.status.success()
    } else {
        !output.status.success() && stderr.contains("TypeError")
    };
    if expected {
        return Ok(());
    }
    let wanted = if stated.accepted { "accept" } else { "refuse" };
    Err(format!("the checker should {wanted} this:\n{stderr}"))
}

#[test]
fn a_stated_type_must_be_exact() {
    let check = |ty: &str| -> Result<(), String> {
        stated_checks("fs.temp_dir", "@fino/fs", &[], "temp_dir", Some(3), ty)?
            .iter()
            .try_for_each(try_stated)
    };
    assert_eq!(check("string"), Ok(()));
    for wrong in [
        "number",
        "string | number",
        "string?",
        "any",
        "unknown",
        "{any}",
    ] {
        assert!(check(wrong).is_err(), "{wrong} passed");
    }
}

#[test]
fn a_registry_entry_on_several_lines_is_not_lost() {
    let registry = "enum Module {\n    Env,\n    Fs,\n}\n\
        \"@fino/env\" => Some(Self::Env),\n\
        \"@fino/fs\" => Some(Self::Fs),\n\
        Self::Env => \"return 1\",\n\
        Self::Fs => \"return 2\",\n";
    assert_eq!(sources(registry).len(), 2);
    let wrapped = registry.replace("=> Some(Self::Fs),", "=> {\n    Some(Self::Fs)\n}");
    let error = std::panic::catch_unwind(|| sources(&wrapped)).unwrap_err();
    let message = error.downcast::<String>().unwrap();
    assert!(message.contains("[\"Fs\"]"), "{message}");
}

#[test]
fn a_block_that_no_test_reads_is_refused() {
    let output = "```text\n1\n```\n";
    let script = "```luau\n--!strict\nprint(1)\n```\n";
    let (examples, problems) = examples_in("fs", &format!("{script}\n{output}"));
    assert_eq!((examples.len(), problems), (1, Vec::new()));
    for hidden in [
        "- Decode it:\n\n  ```lua\n  print(1)\n  ```\n",
        "- ```luau\n  print(1)\n  ```\n",
        "Decode it:\n  ```luau\n  print(1)\n  ```\n",
        "> ```luau\n> print(1)\n> ```\n",
        "~~~lua\nprint(1)\n~~~\n",
        "````luau\nprint(1)\n```\n",
        "Decode it:\n\n    print(1)\n",
        "Decode it:\n\n\tprint(1)\n",
        "<pre>\nprint(1)\n</pre>\n",
    ] {
        let (_, problems) = examples_in("fs", &format!("{script}\n{output}\n{hidden}"));
        assert!(!problems.is_empty(), "accepted:\n{hidden}");
    }
    for input in ["text file=a.txt", "text stdin"] {
        let late = format!("{script}\n{output}\n```{input}\n1\n```\n");
        let (_, problems) = examples_in("fs", &late);
        assert!(!problems.is_empty(), "```{input} after the last example");
    }
    for fence in [
        "lua",
        "",
        "sh",
        "json",
        "text args=1",
        "luau stderr",
        "luau platforms=unix",
        "luau platforms=unix reason=\"\"",
        "luau reason=\"why\"",
        "luau status=0",
        "luau status=256",
        "text status=2",
    ] {
        let extra = format!("{script}\n{output}\n```{fence}\nprint(1)\n```\n");
        let (_, problems) = examples_in("fs", &extra);
        assert!(!problems.is_empty(), "```{fence} was accepted");
    }
    assert!(
        built()
            .examples
            .iter()
            .any(|example| example.module == "README")
    );
}

#[test]
fn a_declaration_or_member_without_details_is_reported() {
    let source = "export type Size = {width: number}\n\
        local function area(size: Size): number return size.width end\n\
        return {area = area}\n";
    let example = "```luau\n--!strict\nprint(1)\n```\n\n```text\n1\n```\n";
    let prose = format!(
        "Sizes.\n\n## area\n\nReturns it.\n\n{example}\n## type Size\n\nA size.\n\n- `width`: the width.\n"
    );
    assert_eq!(missing_in(source, &prose), Vec::<String>::new());
    assert!(
        missing_in(&source.replace("(size: Size)", "(size)"), &prose)
            .contains(&"sample.area: the declaration gives parameter size no type".to_owned())
    );
    assert_eq!(
        missing_in(source, &prose.replace("the width.", "")),
        ["sample.Size.width"]
    );
    let write = source.replace("{width", "{write width");
    assert!(std::panic::catch_unwind(|| missing_in(&write, &prose)).is_err());
}

#[test]
fn pages_say_which_fields_and_contexts_a_script_gets() {
    let page = |name: &str| &built().pages[name];
    for (name, bullet) in [
        ("process.md", "- `read pid: number`: "),
        ("process.md", "- `read Child.write(data: string): ()`: "),
        ("process.md", "- `timeout: number?`: "),
    ] {
        assert!(page(name).contains(bullet), "{name}: {bullet}");
    }
    let satisfied = "It satisfies all of these types.";
    for (name, expected) in [
        ("process.md", satisfied),
        ("fs.md", satisfied),
        ("agent.md", "only a program that embeds Fino can."),
        ("mcp.md", "`fino --mcp` adds it when the script runs."),
    ] {
        assert!(page(name).contains(expected), "{name}: {expected}");
        assert_eq!(
            page(name).contains(satisfied),
            expected == satisfied,
            "{name}"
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
    let status = output.status.code() == Some(example.status.into());
    if status && stdout == example.stdout && stderr == example.stderr {
        return Ok(());
    }
    Err(format!(
        "{}, expected status {}\nexpected output:\n{}\nactual output:\n{stdout}\nexpected standard error:\n{}\nactual standard error:\n{stderr}",
        output.status, example.status, example.stdout, example.stderr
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
        write.starts_with("- `read Child.write(data: string): ()`: "),
        "{write}"
    );
    assert!(child.contains(write.lines().next().unwrap()), "{child}");
    let option = doc(&["process.RunOptions.timeout"]).1;
    assert!(option.starts_with("- `timeout: number?`: "), "{option}");
    assert!(option.lines().all(|line| line.len() <= 80), "{option}");

    // The pages write methods with a colon, and types include other types.
    let query = doc(&["sqlite.Statements.query"]);
    assert!(
        query.1.starts_with("- `read Statements:query("),
        "{query:?}"
    );
    assert_eq!(doc(&["sqlite.Statements:query"]), query);
    assert_eq!(doc(&["sqlite.Connection:query"]), query);
    let cwd = doc(&["process.SpawnOptions.cwd"]);
    assert_eq!(cwd.0, Some(0));
    assert_eq!(doc(&["process.PtyOptions.cwd"]), cwd);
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
        ("process.Child:wiat", "process.Child.wait", process),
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
    for args in [
        &["fs", "json"][..],
        &["fs", "--json"],
        &["--json", "fs", "io"],
        &["--json", "--json"],
    ] {
        let (status, stdout, stderr) = doc(args);
        assert_eq!((status, stdout.as_str()), (Some(1), ""), "{args:?}");
        assert_eq!(stderr, usage, "{args:?}");
    }
}

fn doc_json(args: &[&str]) -> Vec<Value> {
    let (status, stdout, stderr) = doc(&[&["--json"], args].concat());
    assert_eq!((status, stderr.as_str()), (Some(0), ""), "{args:?}");
    stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line}")))
        .collect()
}

/// The names under the `## fs.read` and `### type Metadata` headings of the
/// pages that describe public modules.
fn headings() -> (Vec<String>, Vec<String>) {
    let (mut exports, mut types) = (Vec::new(), Vec::new());
    for module in &built().modules {
        let page = &built().pages[&format!("{}.md", slug(module))];
        // Only a public page links to its entries.
        if !page.contains("](#") {
            continue;
        }
        let title = module.strip_prefix("@fino/").unwrap_or(module);
        for line in page.lines() {
            if let Some(ty) = line.strip_prefix("### type ") {
                types.push(format!("{title}.{ty}"));
            } else if let Some((_, name)) = line
                .strip_prefix("## ")
                .and_then(|heading| heading.split_once('.'))
            {
                exports.push(format!("{title}.{name}"));
            }
        }
    }
    (exports, types)
}

#[test]
fn json_has_every_entry_of_the_public_pages() {
    let name = |record: &Value| record["name"].as_str().unwrap().to_owned();
    let (exports, types) = headings();
    assert!(exports.len() > 90 && types.len() > 70);
    let list = doc_json(&[]);
    assert_eq!(list.iter().map(name).collect::<Vec<_>>(), exports);

    let known: Vec<_> = exports.iter().chain(&types).cloned().collect();
    let mut recorded: Vec<_> = built().records.iter().map(name).collect();
    let mut expected = known.clone();
    recorded.sort();
    expected.sort();
    assert_eq!(recorded, expected);
    for record in &built().records {
        for key in ["types", "includes"] {
            for name in record[key].as_array().into_iter().flatten() {
                let name = name.as_str().unwrap();
                assert!(known.iter().any(|known| known == name), "{record}: {name}");
            }
        }
    }
    assert_eq!(built().pages[RECORDS].lines().count(), known.len());

    let modules: Vec<_> = ["fs", "@fino/process", "@lune/fs"]
        .iter()
        .flat_map(|module| doc_json(&[module]))
        .collect();
    let expected: Vec<_> = list
        .into_iter()
        .filter(|record| {
            let name = name(record);
            ["fs.", "process.", "@lune/fs."]
                .iter()
                .any(|module| name.starts_with(module))
        })
        .collect();
    assert_eq!(modules, expected);
}

#[test]
fn json_describes_a_function_a_value_a_type_and_a_member() {
    assert_eq!(
        doc_json(&["process.run"]),
        [json!({
            "name": "process.run",
            "kind": "function",
            "signature": "process.run(ctx: Context, argv: {string}, options: RunOptions?): RunResult",
            "summary": "Runs a program, waits for it to exit and returns the result.",
            "params": [
                {"name": "ctx", "type": "Context", "optional": false},
                {"name": "argv", "type": "{string}", "optional": false},
                {"name": "options", "type": "RunOptions?", "optional": true},
            ],
            "returns": "RunResult",
            "types": ["process.RunOptions", "process.RunResult"],
        })]
    );
    let null = &doc_json(&["json.null"])[0];
    assert_eq!(
        (&null["kind"], &null["type"]),
        (&json!("value"), &json!("unknown"))
    );
    let kind = &doc_json(&["fs.Kind"])[0];
    assert_eq!(kind["kind"], "type");
    assert!(
        kind["type"].as_str().unwrap().starts_with("\"file\" | "),
        "{kind}"
    );

    let timeout = json!({
        "name": "process.RunOptions.timeout",
        "summary": "the time limit in seconds, a number above 0. Fractions are allowed. Default: none.",
        "type": "number?",
        "optional": true,
    });
    assert_eq!(doc_json(&["process.RunOptions.timeout"]), [timeout]);
    for (name, read_only) in [
        ("process.Child.pid", json!(true)),
        ("process.Child.wait", json!(true)),
        ("mcp.Client.call_tool", Value::Null),
    ] {
        let member = &doc_json(&[name])[0];
        assert_eq!(member["read_only"], read_only, "{member}");
    }
    // A connection includes the members of the statements type.
    let query = doc_json(&["sqlite.Connection:query"]);
    assert_eq!(query[0]["name"], "sqlite.Statements.query");
    assert_eq!(query, doc_json(&["sqlite.Statements.query"]));
}

#[test]
fn json_reports_an_unknown_name_as_text_does() {
    for query in ["fs.raed", "proces", "process.Child:wiat", "qqqqqqqqqqqq"] {
        let (status, stdout, stderr) = doc(&["--json", query]);
        assert_eq!((status, stdout.as_str()), (Some(1), ""), "{query}");
        assert_eq!(stderr, doc(&[query]).2);
    }
    for query in ["array-sort", "@fino/array-sort.sort"] {
        let (status, stdout, stderr) = doc(&["--json", query]);
        assert_eq!((status, stdout.as_str()), (Some(1), ""), "{query}");
        assert_eq!(
            stderr,
            "array-sort is an internal module without JSON, run `fino doc array-sort` to read its page\n"
        );
    }
}
